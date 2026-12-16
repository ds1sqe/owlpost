//! A Codex worker listens through its own Stop hook. Codex runs the hook
//! each time the model tries to end its turn; the hook waits for mail
//! (`owl inbox -w`) and, when some comes, exits 2 with it on stderr, which
//! Codex hands to the model as its next prompt. While it waits the worker
//! is listening like any other agent, so nothing is typed into its pane.
//!
//! For a linked worktree Codex looks for `.codex/hooks.json` in the
//! worktree, then reads and trusts the main checkout's copy (measured with
//! Codex 0.177.4). So the hook is one entry, written to both, kept out of
//! git and shared by every lane of the repository. Every Codex
//! session there runs it, and it acts only for a lane worker whose record
//! names it. Codex runs it only once trusted: its hash is recorded in the
//! Codex home's `config.toml` through the Codex app server, and taken out
//! when the last lane that uses it stops.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use super::codex::Local;
use super::error::{Error, Result};
use crate::cli::{Ctx, git_exclude, repo_root};
use crate::util;

/// How long Codex lets the hook run, and how long the hook waits for mail
/// inside that: a turn that waits longer ends, and later mail is typed.
const TIMEOUT: u64 = 3600;
const WAIT: u64 = 3300;
const FILE: &str = ".codex/hooks.json";

/// The hook's command line: this owl. It finds its agent and root as any
/// owl call in the worktree does, so one line serves every lane.
fn command(exe: &Path) -> String {
    format!(
        "'{}' lane hook",
        exe.to_string_lossy().replace('\'', r"'\''")
    )
}

/// The hook files: the main checkout's, which Codex reads and trusts, and
/// the worktree's, by which it finds it. One path when they are the same.
fn files(wt: &Path) -> Vec<PathBuf> {
    let mut paths = vec![repo_root(wt).join(FILE), wt.join(FILE)];
    paths.dedup();
    paths
}

/// Put `ours` in the file at `path` (or take it out, with `None`), keeping
/// every other hook in it. A file left with nothing in it goes.
fn edit(path: &Path, ours: Option<&Value>) -> Result<()> {
    let mut file: Value = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    if !file["hooks"].is_object() {
        file["hooks"] = json!({});
    }
    let mut stop: Vec<Value> = file["hooks"]["Stop"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    // Unchanged when ours is there: its place in the file is part of the
    // key Codex trusts it by, and other lanes use that key.
    if ours.is_some_and(|o| stop.contains(o)) {
        return Ok(());
    }
    stop.retain(|g| !is_ours(g));
    stop.extend(ours.cloned());
    if stop.is_empty() {
        file["hooks"].as_object_mut().map(|h| h.remove("Stop"));
    } else {
        file["hooks"]["Stop"] = Value::Array(stop);
    }
    if file["hooks"].as_object().is_some_and(|h| h.is_empty())
        && file.as_object().is_some_and(|f| f.len() == 1)
    {
        let _ = fs::remove_file(path);
        // The folder goes too when owl's file was all there was in it.
        let _ = path.parent().map(fs::remove_dir);
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, format!("{file:#}\n"))?;
    Ok(())
}

fn is_ours(group: &Value) -> bool {
    group["hooks"].as_array().is_some_and(|hooks| {
        hooks.iter().any(|h| {
            h["command"]
                .as_str()
                .is_some_and(|c| c.ends_with(" lane hook"))
        })
    })
}

/// Write the hook into the repository and have Codex trust it. Returns
/// the key Codex knows it by. `trust_project` also marks the repository
/// trusted, as answering Codex's trust dialog would; without that trust
/// Codex loads no project hook.
pub fn install(home: &Path, wt: &Path, exe: &Path, trust_project: bool) -> Result<String> {
    let main = repo_root(wt);
    let m = main.to_string_lossy().into_owned();
    if util::ok("git", &["-C", &m, "ls-files", "--error-unmatch", FILE]) {
        return Err(Error::Failed(format!(
            "the repository tracks {FILE}, which owl leaves alone"
        )));
    }
    let cmd = command(exe);
    let ours = json!({"hooks": [{"type": "command", "command": cmd, "timeout": TIMEOUT}]});
    for path in files(wt) {
        edit(&path, Some(&ours))?;
    }
    git_exclude(&main, FILE);

    let mut codex = Local::start(home)?;
    if trust_project {
        codex.write(&format!("projects.\"{m}\".trust_level"), json!("trusted"))?;
    }
    let listed = codex.call("hooks/list", json!({"cwds": [wt.to_string_lossy()]}))?;
    let hook = listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|e| e["hooks"].as_array().cloned().unwrap_or_default())
        .find(|h| h["eventName"] == "stop" && h["command"].as_str() == Some(cmd.as_str()))
        .ok_or_else(|| {
            Error::Failed(format!(
                "Codex loads no hook for {}: {m} is not a trusted project (lane start --trust)",
                wt.display()
            ))
        })?;
    let (key, hash) = (
        hook["key"].as_str().unwrap_or_default().to_string(),
        hook["currentHash"].as_str().unwrap_or_default(),
    );
    if hook["trustStatus"] != "trusted" {
        codex.write(&format!("hooks.state.\"{key}\".trusted_hash"), json!(hash))?;
    }
    Ok(key)
}

/// Take the hook's trust back and the hook out of the repository; the
/// caller knows that no other lane uses it.
pub fn remove(home: &Path, wt: &Path, key: &str) -> Result<()> {
    for path in files(wt) {
        edit(&path, None)?;
    }
    Local::start(home)?.write(&format!("hooks.state.\"{key}\""), Value::Null)
}

/// `owl lane hook`: what Codex runs when a session in the repository tries
/// to end its turn. Anyone but a lane worker that listens this way, a
/// human's own session included, goes on at once.
pub fn run(ctx: &Ctx, root: Option<&Path>) -> Result<u8> {
    // Codex sends the hook's input on stdin; owl needs none of it.
    let _ = io::stdin().read_to_end(&mut Vec::new());
    let Ok(me) = ctx.my_inbox() else {
        return Ok(0);
    };
    if ctx.store.get(me, "hook").is_empty()
        || matches!(ctx.store.get(me, "state").as_str(), "stopped" | "failed")
    {
        return Ok(0);
    }
    let wait = util::env_u64("OWL_HOOK_WAIT", WAIT);
    let out = Command::new(std::env::current_exe()?)
        .args(
            root.iter()
                .flat_map(|r| [PathBuf::from("--root"), r.to_path_buf()]),
        )
        .args(["--as", me, "inbox", "-w"])
        .env("OWL_WAIT", wait.to_string())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    let mail = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || mail.trim().is_empty() {
        return Ok(0);
    }
    eprintln!(
        "OWL: mail for {me} came in as you were finishing; it is now read. Handle it as the owlpost \
         protocol says before you end your turn:\n{}",
        mail.trim_end()
    );
    Ok(2)
}
