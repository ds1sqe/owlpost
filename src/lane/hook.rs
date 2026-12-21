//! A Codex worker listens through its own Stop hook. Codex runs the hook
//! each time the model tries to end its turn; the hook waits for mail and,
//! when some comes, exits 2 with it on stderr, which Codex hands to the
//! model as its next prompt. While it waits the worker is listening like
//! any other agent, so nothing is typed into its pane.
//!
//! For a linked worktree Codex looks for `.codex/hooks.json` in the
//! worktree, then reads and trusts the main checkout's copy (measured with
//! Codex 0.177.4). So the hook is one entry, written to both, kept out of
//! git and shared by every lane of the repository. Every Codex session
//! there runs it; it acts only for the lane worker whose session it is.
//! Codex runs it only once trusted: its hash is recorded in the Codex
//! home's `config.toml` through the Codex app server, and taken out when
//! the last lane that uses it stops.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use super::codex::Local;
use super::error::{Error, Result};
use crate::cli::{git_exclude, repo_root};
use crate::store::Store;
use crate::util;

/// How long Codex lets the hook run, and how long the hook waits for mail
/// inside that: a turn that waits longer ends, and later mail is typed.
const TIMEOUT: u64 = 3600;
const WAIT: u64 = 3300;
const FILE: &str = ".codex/hooks.json";

/// The hook's command line: this owl. It finds its agent and root from
/// the lane's session, so one line serves every lane.
fn command(exe: &Path) -> String {
    format!(
        "'{}' lane hook",
        exe.to_string_lossy().replace('\'', r"'\''")
    )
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

/// The main checkout's hook file, which a recorded key names.
fn main_file(key: &str) -> Option<PathBuf> {
    key.rsplit_once(":stop:")
        .map(|(file, _)| PathBuf::from(file))
}

/// A hook file as owl may change it: absent, or a JSON object whose
/// `hooks` is an object and whose `Stop`, if any, is a list. Anything else
/// is the user's and is left alone.
fn read(path: &Path) -> Result<Value> {
    let Ok(text) = fs::read_to_string(path) else {
        return Ok(json!({"hooks": {}}));
    };
    let fine = |v: &Value| {
        v.is_object()
            && (v.get("hooks").is_none() || v["hooks"].is_object())
            && v.get("hooks")
                .and_then(|h| h.get("Stop"))
                .is_none_or(Value::is_array)
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(mut v) if fine(&v) => {
            if v.get("hooks").is_none() {
                v["hooks"] = json!({});
            }
            Ok(v)
        }
        _ => Err(Error::Failed(format!(
            "{} is not a hooks file owl can edit",
            path.display()
        ))),
    }
}

fn write(path: &Path, file: &Value) -> Result<()> {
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

/// The owl hook group of a file, if it has one.
fn group_in(file: &Value) -> Option<Value> {
    file["hooks"]["Stop"]
        .as_array()?
        .iter()
        .find(|g| is_ours(g))
        .cloned()
}

fn tracked(dir: &Path) -> bool {
    util::ok(
        "git",
        &[
            "-C",
            &dir.to_string_lossy(),
            "ls-files",
            "--error-unmatch",
            FILE,
        ],
    )
}

/// Write the hook into the repository and have Codex trust it. Returns
/// the key Codex knows it by. `trust_project` also marks the repository
/// trusted, as answering Codex's trust dialog would; without that trust
/// Codex loads no project hook. A hook Codex ends up not running is taken
/// out again: every file goes back to what it was.
pub fn install(home: &Path, wt: &Path, exe: &Path, trust_project: bool) -> Result<String> {
    let main = repo_root(wt);
    if tracked(&main) || tracked(wt) {
        return Err(Error::Failed(format!(
            "the repository tracks {FILE}, which owl leaves alone"
        )));
    }
    let (main_path, wt_path) = (main.join(FILE), wt.join(FILE));
    let mut main_file = read(&main_path)?;
    let mut wt_file = read(&wt_path)?;
    // An owl hook already there serves this lane too, whichever owl wrote
    // it: its place and text are the key and hash Codex trusts it by.
    let ours = group_in(&main_file).unwrap_or_else(
        || json!({"hooks": [{"type": "command", "command": command(exe), "timeout": TIMEOUT}]}),
    );
    let cmd = ours["hooks"][0]["command"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let mut files = vec![(main_path, &mut main_file)];
    if wt != main {
        files.push((wt_path, &mut wt_file));
    }
    // The files this call changes, as they were.
    let mut before = Vec::new();
    let mut written = Ok(());
    for (path, file) in files {
        if group_in(file).as_ref() != Some(&ours) {
            before.push((path.clone(), file.clone()));
            let mut stop = file["hooks"]["Stop"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            stop.retain(|g| !is_ours(g));
            stop.push(ours.clone());
            file["hooks"]["Stop"] = Value::Array(stop);
            written = write(&path, file);
            if written.is_err() {
                break;
            }
        }
    }
    let key = written.and_then(|()| {
        git_exclude(&main, FILE);
        trust(home, wt, &main, &cmd, trust_project)
    });
    if key.is_err() {
        for (path, was) in &before {
            let _ = write(path, was);
        }
    }
    key
}

/// Have Codex trust the hook it loads for `wt` with the command `cmd`, and
/// return its key.
fn trust(home: &Path, wt: &Path, main: &Path, cmd: &str, trust_project: bool) -> Result<String> {
    let m = main.to_string_lossy();
    let mut codex = Local::start(home)?;
    if trust_project {
        codex.write(
            &format!("projects.{}.trust_level", quoted(&m)),
            json!("trusted"),
        )?;
    }
    let listed = codex.call("hooks/list", json!({"cwds": [wt.to_string_lossy()]}))?;
    let hook = listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|e| e["hooks"].as_array().cloned().unwrap_or_default())
        .find(|h| h["eventName"] == "stop" && h["command"].as_str() == Some(cmd))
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
        codex.write(
            &format!("hooks.state.{}.trusted_hash", quoted(&key)),
            json!(hash),
        )?;
    }
    Ok(key)
}

/// A key path segment, quoted for `config/batchWrite`.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Take a stopped lane's hook back. The worktree's copy is its own; the
/// main checkout's entry stays while `file_used` (another live lane of the
/// repository uses it), and the trust while `trust_used` (one does with
/// the same Codex home).
pub fn remove(home: &Path, wt: &Path, key: &str, file_used: bool, trust_used: bool) -> Result<()> {
    let mut paths = vec![wt.join(FILE)];
    if !file_used {
        paths.extend(main_file(key));
    }
    paths.dedup();
    for path in paths {
        let mut file = read(&path)?;
        if let Some(stop) = file["hooks"]["Stop"].as_array_mut() {
            stop.retain(|g| !is_ours(g));
            if stop.is_empty() {
                file["hooks"].as_object_mut().map(|h| h.remove("Stop"));
            }
            write(&path, &file)?;
        }
    }
    if trust_used {
        return Ok(());
    }
    Local::start(home)?.write(&format!("hooks.state.{}", quoted(key)), Value::Null)
}

/// `owl lane hook`: what Codex runs when a session in the repository tries
/// to end its turn. It acts only for the lane worker whose session it is:
/// the agent whose recorded Codex thread is the session Codex names, with
/// a hook on its record and still running. (Codex does not pass its own
/// environment on to a hook, so `OWL_AGENT` is only a fallback for a
/// session Codex does not name.) Anyone else, a human's own session in the
/// same worktree included, goes on at once.
pub fn run(store: &Store, root: Option<&Path>) -> Result<u8> {
    let mut input = String::new();
    let _ = io::stdin().read_to_string(&mut input);
    let session = serde_json::from_str::<Value>(&input)
        .ok()
        .and_then(|v| v["session_id"].as_str().map(String::from))
        .unwrap_or_default();
    let hooked = |agent: &String| {
        !store.get(agent, "hook").is_empty()
            && !matches!(store.get(agent, "state").as_str(), "stopped" | "failed")
    };
    let me = if session.is_empty() {
        std::env::var("OWL_AGENT")
            .ok()
            .filter(|a| store.registered(a) && hooked(a))
    } else {
        store
            .agents()
            .into_iter()
            .find(|a| store.get(a, "thread") == session && hooked(a))
    };
    let Some(me) = me else {
        return Ok(0);
    };
    // Listen in this process, so that when Codex ends the hook the
    // listening ends with it.
    let beat = store.heartbeat(&me);
    let (limit, start) = (util::env_u64("OWL_HOOK_WAIT", WAIT), util::now());
    while store.unread(&me).is_empty() {
        if util::now() - start >= limit {
            fs::write(&beat, "off\n")?;
            return Ok(0);
        }
        fs::write(&beat, format!("{}\n", util::now()))?;
        util::sleep(1);
    }
    fs::write(&beat, "off\n")?;
    let out = Command::new(std::env::current_exe()?)
        .args(
            root.iter()
                .flat_map(|r| [PathBuf::from("--root"), r.to_path_buf()]),
        )
        .args(["--as", &me, "inbox"])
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
