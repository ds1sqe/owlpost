//! Wake an agent about its unread mail. A wake-up says only "your inbox
//! has unread mail"; the files are the messages.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::error::{Error, Result};
use super::tmux;
use crate::store::{Message, Store};
use crate::util;

/// An agent's epoch: eight hex digits, new for each incarnation.
pub fn is_epoch(s: &str) -> bool {
    s.len() == 8
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Wake `agent`. One that listens (its own `watch` or `wait` wrote a
/// heartbeat in the last 30 s) needs nothing more. For one that does not,
/// the transport in its record is the fallback, or `via` (the watchdog's):
///
/// - `tmux`: types `\OWL{1:owl:<epoch>:<id>}LWO/` into the agent's
///   owl-owned pane, only when its input box is empty.
/// - `codex-queue`: `codex queue` into the agent's thread.
/// - `monitor`: none; the mail waits until the agent listens again.
///
/// No second wake goes out while the last one is unconsumed (no receipt
/// since) and younger than `gap` seconds: the agent reads its whole inbox
/// when that wake lands.
///
/// `Ok` says what happened: woken, still pending, or nothing unread that
/// is worth waking for: quiet mail waits for other mail.
/// `NotDelivered` means the mail is saved and nothing woke the agent.
pub fn wake(store: &Store, agent: &str, via: Option<&str>, gap: u64) -> Result<String> {
    if !store.registered(agent) {
        return Err(Error::Usage(format!("unknown agent: {agent}")));
    }
    if store.loud(agent).is_empty() {
        return Ok(format!("{agent}: nothing unread to wake it for"));
    }
    let outcome = attempt(store, agent, via, gap);
    // The log is where "was it woken, and how" can be looked up later.
    match &outcome {
        Ok(how) => store.log(&format!("wake: {how}")),
        Err(e) => store.log(&format!("wake: not woken: {e}")),
    }
    outcome
}

fn attempt(store: &Store, agent: &str, via: Option<&str>, gap: u64) -> Result<String> {
    let (quiet, unread): (Vec<Message>, Vec<Message>) =
        store.unread(agent).into_iter().partition(Message::quiet);
    let Some(oldest) = unread.first() else {
        return Ok(format!("{agent}: nothing unread to wake it for"));
    };
    let line = format!(
        "OWL: inbox {agent} has {} unread {}",
        unread.len(),
        Message::tally(&unread, quiet.len())
    );
    let now = util::now();
    let wake_file = store.state.join("agents").join(agent).join("wake");
    // Written before sending, so a reader faster than the transport still
    // counts as having consumed the wake.
    let record = |transport: &str| fs::write(&wake_file, format!("{now} {transport}\n"));
    let pending = || {
        util::mtime(&wake_file).is_some_and(|woken| {
            let consumed = store.last_read(agent).is_some_and(|read| read > woken);
            !consumed && now.saturating_sub(util::mtime_secs(&wake_file)) < gap
        })
    };
    let still_pending = || Ok(format!("{agent}: previous wake still pending"));
    let recorded = store.get(agent, "wake");

    // An agent that listens sees the mail itself: its own watch or wait is
    // running. The recorded transport is the fallback for one that does not.
    let beat = store.last_beat(agent);
    // No wake is recorded for it: should the listening have ended
    // unseen (a wait that was killed), the next attempt must not be held
    // back as "still pending".
    if via.is_none() && store.listening(agent) {
        return Ok(format!("{agent}: its watch delivers ({line})"));
    }

    match via.unwrap_or(&recorded) {
        "tmux" => {
            if pending() {
                return still_pending();
            }
            let pane = store.get(agent, "pane");
            if pane.is_empty() || store.get(agent, "owner") != "owl" {
                return Err(Error::NotDelivered(format!(
                    "{agent}: no owl-owned pane to type into"
                )));
            }
            let epoch = store.get(agent, "epoch");
            if !is_epoch(&epoch) {
                return Err(Error::NotDelivered(format!(
                    "{agent}: no epoch yet (its handshake has not finished); not typing"
                )));
            }
            let server = store.get(agent, "tmux");
            let full = tmux::pane_lines(&server, &pane);
            let tail = &full[full.len().saturating_sub(8)..];
            // The empty box is recognized by Codex's placeholder text;
            // recheck this when Codex changes its input box.
            if !tail.iter().any(|l| l.starts_with("› Ask Codex")) {
                return Err(Error::NotDelivered(format!(
                    "{agent}: input box not empty or pane gone; not typing"
                )));
            }
            let busy = tail.iter().any(|l| l.contains("esc to interrupt"));
            // While Codex works, one queued marker is enough: it runs when
            // the turn ends and the worker reads its whole inbox. When Codex
            // is idle, a queued marker is stuck (a turn that failed, e.g. on
            // 429, leaves its queue unsent), so a fresh one is submitted.
            if busy && full.iter().any(|l| l.contains("↳ \\OWL{")) {
                return Ok(format!("{agent}: a wake is already queued"));
            }
            record("tmux")?;
            tmux::send_keys(
                &server,
                &pane,
                &["-l", &format!("\\OWL{{1:owl:{epoch}:{}}}LWO/", oldest.id)],
            );
            util::sleep(1); // a Tab or Enter sent right after typing is lost
            tmux::send_keys(&server, &pane, &[if busy { "Tab" } else { "Enter" }]);
            Ok(format!("{line} -> typed into {pane}"))
        }
        "codex-queue" => {
            if pending() {
                return still_pending();
            }
            let thread = store.get(agent, "thread");
            if thread.is_empty() {
                return Err(Error::Failed(format!("{agent}: no thread recorded")));
            }
            record("codex-queue")?;
            let home = Some(store.get(agent, "codex_home"))
                .filter(|h| !h.is_empty())
                .map_or_else(|| util::home().join(".codex"), PathBuf::from);
            let queued = Command::new("codex")
                .env("CODEX_HOME", home)
                .args(["queue", "--thread", &thread, "--message", &line])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if queued {
                Ok(format!("{line} -> codex queue {thread}"))
            } else {
                let _ = fs::remove_file(&wake_file);
                Err(Error::Failed(format!("{agent}: codex queue failed")))
            }
        }
        "monitor" => {
            let last = if beat == 0 {
                "never".to_string()
            } else {
                util::iso(beat)
            };
            Err(Error::NotDelivered(format!(
                "{agent}: {} unread saved (oldest {id}); its watch is not running (last heartbeat {last}), \
                 so nothing woke it. Do not resend: `owl status {id}` says when it is read. \
                 {agent} re-arms with `owl watch`.",
                unread.len(),
                id = oldest.id
            )))
        }
        _ => Err(Error::NotDelivered(format!(
            "{agent}: no wake transport recorded"
        ))),
    }
}

/// The newest Codex thread (rollout file) for `cwd` in `home`, written
/// since `since`.
pub fn thread(home: &Path, cwd: &Path, since: u64) -> Option<String> {
    // The first line of a rollout file is session_meta with its cwd near
    // the start; the line is huge, so only its head is read.
    let needle = format!("\"cwd\":\"{}\"", cwd.display());
    let mut found: Vec<PathBuf> = Vec::new();
    let mut dirs = vec![home.join("sessions")];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("rollout-")
                || !name.ends_with(".jsonl")
                || util::mtime_secs(&path) < since
            {
                continue;
            }
            let mut head = [0u8; 4096];
            let n = File::open(&path)
                .and_then(|mut f| f.read(&mut head))
                .unwrap_or(0);
            if String::from_utf8_lossy(&head[..n]).contains(&needle) {
                found.push(path);
            }
        }
    }
    found.sort();
    // rollout-<date>-<uuid>.jsonl
    let stem = found.last()?.file_stem()?.to_str()?;
    let id = stem.get(stem.len().checked_sub(36)?..)?;
    util::is_uuid(id).then(|| id.to_string())
}
