//! The watchdog: one per root, measuring every agent from outside.
//!
//! Each tick, for every agent that is not stopped or failed:
//! - health: a Codex agent's owl pane exists and Codex still runs in it; any
//!   other agent's watch heartbeat is under 30 s old, or its owl pane has
//!   printed something of late. Failing for `OWL_SUSPECT` s is `suspect`,
//!   which is only logged; for `OWL_UNREACHABLE` s `unreachable` (five
//!   times that for a Claude agent with no owl pane to ask). That, and the
//!   recovery from it, goes to a lane's lead as a note from `owl`, a
//!   lead-less agent's as an alert; that of any other agent that has a lead
//!   (a subagent, busy between two waits) is only logged.
//! - mail unread for `OWL_REWAKE` s, quiet mail apart: wake again, backing off to 600 s plus
//!   jitter. After two unanswered wakes, one failed wake, or when
//!   unreachable: the fallback.
//! - fallback: a Codex agent in a owl-owned pane gets the marker typed;
//!   otherwise one note per stuck message goes to its lead, or an alert.
//!   Never keys into a human's pane.
//! - a subagent (no lane, has a lead) has nothing to be woken by: its
//!   lead gets one note per stuck message once that has waited
//!   `OWL_UNREACHABLE` s while the agent was not listening.
//! - about once a minute, a second Codex thread working in a Codex lane's
//!   worktree is reported to its lead, once per thread; never stopped.
//!
//! It exits after `OWL_SUPER_IDLE` s with no active lane.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::codex;
use super::error::Result;
use super::{tmux, wake};
use crate::out;
use crate::store::{self, Kind, Outgoing, Store};
use crate::util;

#[derive(Default)]
struct Track {
    /// When liveness was first missing.
    down_since: Option<u64>,
    attempts: u32,
    last_wake: u64,
    next_wake: u64,
    /// The stuck message already reported: one report, not one per retry.
    reported: String,
}

struct Sup<'a> {
    store: &'a Store,
    suspect: u64,
    unreachable: u64,
    rewake: u64,
    jitter: u64,
    track: HashMap<String, Track>,
    /// Second threads already reported.
    seen_threads: HashSet<String>,
}

fn lock_file(store: &Store) -> std::io::Result<File> {
    File::options()
        .create(true)
        .append(true)
        .open(store.state.join("super.lock"))
}

/// Start the supervisor of this root so that it outlives the command that
/// asked for it, and the shell tool that ran that command: such a tool
/// ends what it started by its process group. `setsid` gives the
/// supervisor a session of its own. Where there is no `setsid` (macOS has
/// none) it gets a process group of its own, which the standard library
/// can give. One that is not needed finds the lock held and ends at once.
pub fn launch(store: &Store) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    // The same state as ours: the root when there is one, else it finds
    // the XDG directories from the environment it inherits.
    let root = store.root.as_ref().map(|r| r.as_os_str());
    let command = |program: &std::ffi::OsStr, first: &[&std::ffi::OsStr]| {
        let mut command = Command::new(program);
        command.args(first);
        if let Some(root) = root {
            command.arg("--root").arg(root);
        }
        command
            .args(["lane", "super"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    };
    // A setsid that is missing, or that knows no -f, has started nothing.
    if command("setsid".as_ref(), &["-f".as_ref(), exe.as_os_str()])
        .status()
        .is_ok_and(|done| done.success())
    {
        return Ok(());
    }
    command(exe.as_os_str(), &[])
        .process_group(0)
        .spawn()
        .map(drop)
}

/// The process id of the supervisor that runs for this root, if one does.
pub fn running(store: &Store) -> Option<String> {
    let pid = fs::read_to_string(store.state.join("super.pid")).ok()?;
    let pid = pid.trim();
    // Only digits reach `kill`: a negative number would name a group.
    (!pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && util::ok("kill", &["-0", pid]))
        .then(|| pid.to_string())
}

pub fn run(store: &Store) -> Result<()> {
    let state = &store.state;
    store.make_dir(&state.join("agents"))?;
    let lock = lock_file(store)?;
    if lock.try_lock().is_err() {
        out!("a supervisor already runs for {}", state.display());
        return Ok(());
    }
    fs::write(state.join("super.pid"), format!("{}\n", std::process::id()))?;
    let (tick, idle) = (
        util::env_u64("OWL_SUPER_TICK", 10),
        util::env_u64("OWL_SUPER_IDLE", 300),
    );
    let mut sup = Sup {
        store,
        suspect: util::env_u64("OWL_SUSPECT", 30),
        unreachable: util::env_u64("OWL_UNREACHABLE", 120),
        rewake: util::env_u64("OWL_REWAKE", 60),
        jitter: util::env_u64("OWL_JITTER", 10),
        track: HashMap::new(),
        seen_threads: HashSet::new(),
    };
    let (mut idle_since, mut sweep) = (util::now(), 0u64);
    loop {
        let now = util::now();
        sweep += 1;
        if sup.tick(now, sweep) > 0 {
            idle_since = now;
        } else if now - idle_since >= idle {
            sup.log(&format!("no active lane for {idle}s; exiting"));
            break;
        }
        util::sleep(tick);
    }
    let _ = fs::remove_file(state.join("super.pid"));
    drop(lock);
    Ok(())
}

/// End the supervisor of this root and wait until its lock is free, so
/// one started right after does not find it held.
pub fn stop(store: &Store) -> Result<String> {
    let pid_file = store.state.join("super.pid");
    let none = format!("no supervisor for {}", store.state.display());
    if !store.state.is_dir() {
        return Ok(none);
    }
    let lock = lock_file(store)?;
    // Only a running supervisor holds the lock, so the pid file is its own
    // and not a recycled process id.
    if lock.try_lock().is_ok() {
        let _ = fs::remove_file(&pid_file);
        return Ok(none);
    }
    let pid = fs::read_to_string(&pid_file)
        .unwrap_or_default()
        .trim()
        .to_string();
    if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) || !util::ok("kill", &[&pid]) {
        return Ok(none);
    }
    for _ in 0..100 {
        if lock.try_lock().is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = fs::remove_file(&pid_file);
    Ok(format!("stopped supervisor {pid}"))
}

impl Sup<'_> {
    fn log(&self, event: &str) {
        out!("{} {event}", util::iso(util::now()));
        self.store.log(event);
    }

    fn track(&mut self, agent: &str) -> &mut Track {
        self.track.entry(agent.to_string()).or_default()
    }

    /// One pass over every agent; returns how many lanes are active.
    fn tick(&mut self, now: u64, sweep: u64) -> u32 {
        let mut lanes = 0;
        for agent in self.store.agents() {
            let record = self.store.record(&agent);
            let get = |key: &str| store::kv(&record, key);
            let state = get("state");
            // The report box is nobody: its mail waits for the maintainer.
            if matches!(state, "stopped" | "failed") || agent == crate::POSTMASTER {
                continue;
            }
            if get("owner") == "owl" && matches!(state, "starting" | "ok") {
                lanes += 1;
            }
            if sweep % 6 == 1 && get("kind") == "codex" && state == "ok" {
                self.second_threads(&agent, get("thread"), get("codex_home"), get("cwd"));
            }
            // An agent that is no lane and has a lead: a subagent. Whether
            // it lives is nobody's business, only whether it reads.
            let lead = self.lead(&agent);
            let hush = get("owner") != "owl" && !lead.is_empty();
            let health = self.health(&agent, now, get("health"), hush);
            if hush {
                self.stuck(&agent, now);
            } else if state != "starting" {
                // `lane start` proves a starting agent's transport itself,
                // and the agent has no epoch yet to mark a typed wake with.
                self.mail(&agent, now, &health);
            }
        }
        lanes
    }

    fn alive(&self, agent: &str) -> bool {
        let pane = self.store.get(agent, "pane");
        // Whether its CLI still runs in the pane, and when that last
        // printed something.
        let ask = || {
            let seen = tmux::run(
                &self.store.get(agent, "tmux"),
                &[
                    "display",
                    "-p",
                    "-t",
                    &format!("={pane}:"),
                    "#{pane_dead} #{window_activity}",
                ],
            )?;
            let (dead, printed) = seen.split_once(' ')?;
            Some((dead == "0", printed.parse::<u64>().ok()?))
        };
        if self.store.get(agent, "kind") == "codex" {
            return pane.is_empty() || ask().is_some_and(|(runs, _)| runs);
        }
        if util::now().saturating_sub(self.store.last_beat(agent)) < 30 {
            return true;
        }
        // A Claude worker's watch ends with its Monitor, after 30 minutes
        // at most, and starts again only when the command it is in returns.
        // At work its CLI redraws a status line all the time.
        !pane.is_empty()
            && self.store.get(agent, "owner") == "owl"
            && ask().is_some_and(|(runs, printed)| {
                runs && util::now().saturating_sub(printed) < self.unreachable / 2
            })
    }

    /// `hush`: an agent that is no lane and has a lead. A lane that stops
    /// living is a worker gone, and its lead is told, once: `suspect` is
    /// only logged, and so is a recovery from it. Any other agent listens
    /// by waiting and is busy between two waits: its silence is only
    /// written down, and what its lead hears about is mail it leaves unread
    /// (`mail`).
    fn health(&mut self, agent: &str, now: u64, was: &str, hush: bool) -> String {
        // A Claude lane with no owl pane to ask. In a long command it looks
        // like one that is gone, so it gets more time.
        let blind =
            self.store.get(agent, "kind") == "claude" && self.store.get(agent, "owner") != "owl";
        if self.alive(agent) {
            self.track(agent).down_since = None;
            if !was.is_empty() && was != "ok" {
                let _ = self.store.update(agent, &[("health", "ok")]);
                let what = format!("recovered (was {was})");
                if (hush && !blind) || was != "unreachable" {
                    self.log(&format!("{agent}: {what}"));
                } else {
                    self.tell(agent, &what);
                }
            }
            return "ok".into();
        }
        let down = now - *self.track(agent).down_since.get_or_insert(now);
        let health = if down >= self.unreachable * if blind { 5 } else { 1 } {
            "unreachable"
        } else if down >= self.suspect && was != "unreachable" {
            // A watchdog started anew counts from zero, but the lead was
            // told already, and is to hear of the recovery.
            "suspect"
        } else {
            was
        };
        if health != was {
            let _ = self.store.update(agent, &[("health", health)]);
            let what = format!("{health} (no liveness for {down}s)");
            if (hush && !blind) || health == "suspect" {
                self.log(&format!("{agent}: {what}"));
            } else {
                self.tell(agent, &what);
            }
        }
        health.to_string()
    }

    fn mail(&mut self, agent: &str, now: u64, health: &str) {
        let unread = self.store.loud(agent);
        let Some(oldest) = unread.first() else {
            self.track(agent).attempts = 0;
            return;
        };
        let last_read = util::mtime_secs(&self.store.mailbox(agent).join("cur"));
        let (rewake, jitter) = (self.rewake, self.jitter);
        let attempts = {
            let t = self.track(agent);
            if now.saturating_sub(util::mtime_secs(&oldest.path)) < rewake || now < t.next_wake {
                return;
            }
            if last_read > t.last_wake {
                t.attempts = 0;
            }
            t.attempts
        };
        if attempts >= 2 || health == "unreachable" {
            let waited = now.saturating_sub(util::mtime_secs(&oldest.path));
            self.fallback(agent, &oldest.id, unread.len(), waited);
        } else if wake::wake(self.store, agent, None, 0).is_ok() {
            self.log(&format!("re-woke {agent}"));
        } else {
            // A failed transport goes straight to the fallback next tick.
            self.log(&format!("wake {agent} failed"));
            let t = self.track(agent);
            (t.attempts, t.last_wake, t.next_wake) = (2, now, 0);
            return;
        }
        let noise = if jitter > 0 {
            util::random::<2>().map_or(0, u16::from_le_bytes) as u64 % jitter
        } else {
            0
        };
        let t = self.track(agent);
        t.attempts += 1;
        t.last_wake = now;
        t.next_wake = now + (rewake << t.attempts.min(10)).min(600) + noise;
    }

    /// Typing goes through the tmux transport, which owns the rules:
    /// owl-owned pane only, empty box only, one queued marker while busy.
    /// The lead an agent's reports can go to: one that exists, still runs
    /// and is not the agent itself. Empty otherwise.
    fn lead(&self, agent: &str) -> String {
        let lead = self.store.get(agent, "lead");
        let gone = matches!(
            self.store.get(&lead, "state").as_str(),
            "stopped" | "failed"
        );
        if lead == agent || gone || !self.store.registered(&lead) {
            return String::new();
        }
        lead
    }

    /// A subagent has no wake-up to try. Mail it leaves unread is its
    /// lead's to know about once it has waited long while the agent was
    /// not listening: between two waits it is busy, not gone.
    fn stuck(&mut self, agent: &str, now: u64) {
        let unread = self.store.loud(agent);
        let Some(oldest) = unread.first() else {
            return;
        };
        let waited = now.saturating_sub(util::mtime_secs(&oldest.path));
        if waited >= self.unreachable && !self.store.listening(agent) {
            self.report(agent, &oldest.id, unread.len(), waited);
        }
    }

    /// Tell somebody about mail that is stuck, once for each oldest message.
    fn report(&mut self, agent: &str, id: &str, unread: usize, waited: u64) {
        if self.track(agent).reported == id {
            return;
        }
        self.track(agent).reported = id.to_string();
        let last = match self.store.last_beat(agent) {
            0 => "never".to_string(),
            beat => format!("{} ago", util::age(util::now().saturating_sub(beat))),
        };
        self.tell(
            agent,
            &format!(
                "has {unread} unread, the oldest for {}; no wake reaches it (last listened: {last})",
                util::age(waited)
            ),
        );
    }

    /// The last resort for mail no wake-up delivered: type the marker into
    /// a lane's own pane, else tell somebody.
    fn fallback(&mut self, agent: &str, id: &str, unread: usize, waited: u64) {
        let typed = if self.store.get(agent, "kind") == "codex"
            && self.store.get(agent, "owner") == "owl"
        {
            wake::wake(self.store, agent, Some("tmux"), 0).ok()
        } else {
            None
        };
        match typed {
            Some(how) => self.log(&format!("typed wake for {agent} ({id}): {how}")),
            None => self.report(agent, id, unread, waited),
        }
    }
    fn tell(&mut self, agent: &str, what: &str) {
        let lead = self.lead(agent);
        if lead.is_empty() {
            return self.alert(agent, what);
        }
        let task = self.store.get(agent, "task");
        let body = format!("{agent}: {what}");
        let note = Outgoing {
            from: "owl",
            to: &lead,
            kind: Kind::Note,
            re: "",
            task: &task,
            refs: "",
            quiet: false,
            body: &body,
        };
        let _ = self.store.send(&note);
        let _ = wake::wake(self.store, &lead, None, util::env_u64("OWL_WAKE_GAP", 120));
        self.log(&format!("note to {lead}: {body}"));
    }

    /// Shown only on terminals viewing the agent's own session; a bare
    /// display-message lands on whatever terminal was used last. Desktop
    /// notifications only with `OWL_NOTIFY=1`.
    fn alert(&self, agent: &str, what: &str) {
        let msg = format!("owl: {agent}: {what}");
        let (pane, server) = (self.store.get(agent, "pane"), self.store.get(agent, "tmux"));
        if !pane.is_empty()
            && let Some(session) =
                tmux::run(&server, &["display", "-p", "-t", &pane, "#{session_name}"])
        {
            let clients = tmux::run(
                &server,
                &[
                    "list-clients",
                    "-t",
                    &format!("={session}"),
                    "-F",
                    "#{client_name}",
                ],
            );
            for client in clients.unwrap_or_default().lines() {
                tmux::run(
                    &server,
                    &["display-message", "-c", client, "-d", "15000", &msg],
                );
            }
        }
        if std::env::var("OWL_NOTIFY").is_ok_and(|v| v == "1") {
            let _ = Command::new("notify-send").args(["owl", &msg]).status();
        }
        self.log(&format!("alert {agent}: {what}"));
    }

    /// A second Codex thread working in a lane's worktree (an old lane's
    /// thread kept by the shared server) races its worker.
    fn second_threads(&mut self, agent: &str, thread: &str, home: &str, cwd: &str) {
        if thread.is_empty() || home.is_empty() || cwd.is_empty() {
            return;
        }
        let Ok(others) = codex::others(Path::new(home), Path::new(cwd), thread) else {
            return;
        };
        for o in others {
            if !o.working() || !self.seen_threads.insert(o.id.clone()) {
                continue;
            }
            self.tell(
                agent,
                &format!(
                    "a second Codex thread {id} ({}, {} queued, {home}) is working in its worktree; if it is an \
                     old lane's, end it with: owl lane codex {home} stop {id}",
                    o.status,
                    o.queued,
                    id = o.id
                ),
            );
        }
    }
}
