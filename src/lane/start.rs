//! A lane: one worker agent in its own worktree. With tmux, owl starts the
//! worker's CLI in a session it owns, named after the agent; without, it
//! prepares the lane and whoever has a terminal starts the CLI.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use super::error::{Error, Result};
use super::{codex, hook, sup};
use super::{tmux, wake};
use crate::cli::{git_exclude, repo_root};
use crate::store::{self, Kind, Outgoing, Store};
use crate::util;

pub struct Start<'a> {
    pub name: &'a str,
    pub worktree: &'a str,
    pub task: &'a str,
    pub brief: &'a str,
    pub lead: &'a str,
    /// `codex` or `claude`.
    pub kind: &'a str,
    /// Answer the CLI's "trust this folder?" dialog in the lane's pane.
    pub trust: bool,
    pub codex_home: Option<&'a str>,
    /// The CLI's `--model`; without it, the one the lane had before.
    pub model: Option<&'a str>,
    /// Do not start the CLI: print the command for someone else to run.
    pub no_tmux: bool,
}

/// What `start` worked out before anything is launched.
struct Plan {
    wt: PathBuf,
    home: PathBuf,
    /// The CLI command line.
    cmd: String,
    /// The wake transport the lane is proven on.
    transport: String,
    /// owl starts the CLI in a tmux session it owns.
    in_tmux: bool,
}

/// Whether bash takes the text, in double quotes, as this one word. The
/// brackets are for names such as `opus[1m]`.
fn is_model(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._:/@[]".contains(&b))
}

/// Start a worker lane: register the agent, write its hello, launch the
/// CLI with the first prompt as its argument (no typing), find the Codex
/// thread, wait for the hello-ack and prove the wake transport with a note
/// that must get a receipt. Returns the `started ... proven` line.
///
/// tmux is used when it is installed and `no_tmux` is not set. Without it
/// the command to run is printed, the worker's pane is nobody's to type
/// into, and a Codex worker is woken through `codex queue`.
///
/// A start that fails before the hello-ack takes its hello back, so the
/// next start's worker does not read stale mail.
pub fn start(store: &Store, s: &Start) -> Result<String> {
    store::check_name("agent", s.name)?;
    store::check_name("task", s.task)?;
    if !matches!(s.kind, "codex" | "claude") {
        return Err(Error::Usage(format!(
            "bad --kind: {} (codex or claude)",
            s.kind
        )));
    }
    // Another CLI has other models, so its lane does not inherit one.
    let last = Some(store.get(s.name, "model"))
        .filter(|m| !m.is_empty() && store.get(s.name, "kind") == s.kind);
    let model = s.model.map(String::from).or(last);
    if let Some(model) = &model
        && !is_model(model)
    {
        return Err(Error::Usage(format!(
            "bad --model: {model:?} (one word of letters, digits and -._:/@[])"
        )));
    }
    let wt = fs::canonicalize(s.worktree)
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| Error::Usage(format!("no such worktree: {}", s.worktree)))?;
    if !store.registered(s.lead) {
        return Err(Error::Usage(format!(
            "unknown lead agent: {0} (run `owl init {0}` in the lead's directory)",
            s.lead
        )));
    }
    let in_tmux = !s.no_tmux && tmux::available();
    if in_tmux && tmux::has_session("", s.name) {
        return Err(Error::Failed(format!(
            "session {0} exists: owl lane stop {0} first",
            s.name
        )));
    }
    let bound = store::read_config(&wt);
    let bound = store::kv(&bound, "agent");
    if !bound.is_empty()
        && bound != s.name
        && store.registered(bound)
        && !matches!(store.get(bound, "state").as_str(), "stopped" | "failed")
    {
        return Err(Error::Failed(format!(
            "{} is the directory of agent {bound}: a lane needs its own worktree (or stop {bound} first)",
            wt.display()
        )));
    }
    if !wt.join(s.brief).exists() && !Path::new(s.brief).exists() {
        eprintln!(
            "warning: brief {} not found; the worker resolves it from its cwd",
            s.brief
        );
    }
    if util::out(
        "git",
        &["-C", &wt.to_string_lossy(), "status", "--porcelain"],
    )
    .is_some_and(|o| !o.is_empty())
    {
        eprintln!("warning: {} is not clean", wt.display());
    }

    let home = s
        .codex_home
        .map(PathBuf::from)
        .or_else(|| env::var_os("OWL_CODEX_HOME").map(PathBuf::from))
        .or_else(|| env::var_os("CODEX_HOME").map(PathBuf::from))
        .unwrap_or_else(|| util::home().join(".codex"));
    let home = util::realpath_m(&home);
    let codex = s.kind == "codex";
    // A Codex worker is woken by typing into its own owl-owned pane when
    // it has one: codex queue reaches the thread through the shared server,
    // which keeps an old lane's thread alive and would run the wake there
    // too. Without tmux there is no such pane, and codex queue it is.
    let (mut cmd, transport) = if codex {
        (
            env::var("OWL_CODEX").unwrap_or_else(|_| "codex --yolo".into()),
            env::var("OWL_WAKE")
                .unwrap_or_else(|_| if in_tmux { "tmux" } else { "codex-queue" }.into()),
        )
    } else {
        (
            env::var("OWL_CLAUDE")
                .unwrap_or_else(|_| "claude --dangerously-skip-permissions".into()),
            "monitor".into(),
        )
    };
    if let Some(model) = &model {
        cmd += &format!(" --model \"{model}\"");
        if s.model.is_none() {
            eprintln!(
                "{} keeps its model {model} (--model <name> gives it another)",
                s.name
            );
        }
    }
    if transport == "tmux" && !in_tmux {
        return Err(Error::Usage(
            "the tmux wake-up needs a lane that owl starts in tmux".into(),
        ));
    }

    if codex {
        // The shared Codex server keeps a stopped lane's thread loaded and
        // can run input on it, so a thread already working in this worktree
        // would race the new worker. Check the new home and the one this
        // agent used last; never stop a thread this start did not create.
        let last = Some(store.get(s.name, "codex_home"))
            .filter(|h| !h.is_empty())
            .map(PathBuf::from);
        let (mut busy, mut idle) = (Vec::new(), Vec::new());
        for h in [Some(home.clone()), last.filter(|h| *h != home)]
            .into_iter()
            .flatten()
        {
            let Ok(others) = codex::others(&h, &wt, "-") else {
                continue;
            };
            for o in others {
                if o.working() {
                    busy.push(format!(
                        "{}({},{} queued,{})",
                        o.id,
                        o.status,
                        o.queued,
                        h.display()
                    ));
                } else {
                    idle.push(o.id);
                }
            }
        }
        if !busy.is_empty() {
            return Err(Error::Failed(format!(
                "a Codex thread is already working in {}: {}. Stop its lane (owl lane stop <lane>) or let it \
                 finish; owl does not stop threads it did not start",
                wt.display(),
                busy.join(" ")
            )));
        }
        if !idle.is_empty() {
            eprintln!(
                "warning: idle Codex thread(s) loaded in {}, left alone: {}",
                wt.display(),
                idle.join(" ")
            );
        }
    }

    // Stopped by an owl that wrote no time: what it had open is over.
    if store.get(s.name, "since").is_empty()
        && matches!(store.get(s.name, "state").as_str(), "stopped" | "failed")
    {
        store.put(s.name, &[("since", &util::stamp_now())])?;
    }
    // The inbox survives a restart, so a new incarnation reads what it missed.
    store.put(
        s.name,
        &[
            ("kind", s.kind),
            ("wake", &transport),
            (
                "notify",
                &if transport == "monitor" {
                    String::new()
                } else {
                    crate::ADDON.to_string()
                },
            ),
            ("state", "starting"),
            ("owner", if in_tmux { "owl" } else { "human" }),
            ("pane", if in_tmux { s.name } else { "" }),
            ("tmux", ""),
            ("cwd", &wt.to_string_lossy()),
            ("task", s.task),
            ("lead", s.lead),
            ("model", model.as_deref().unwrap_or("")),
            ("codex_home", &util::realpath_m(&home).to_string_lossy()),
            ("thread", ""),
            ("epoch", ""),
            ("proven", ""),
        ],
    )?;
    let body = format!(
        "name: {}\nlead: {}\ntask: {}\nbrief: {}\ndir: .owl\nprotocol: 4",
        s.name, s.lead, s.task, s.brief
    );
    let hello = store.send(&Outgoing {
        from: s.lead,
        to: s.name,
        kind: Kind::Hello,
        re: "",
        task: s.task,
        refs: "",
        quiet: false,
        body: &body,
    })?;

    let plan = Plan {
        wt,
        home,
        cmd,
        transport,
        in_tmux,
    };
    let mut acked = false;
    let started = bring_up(store, s, &plan, &hello, &mut acked);
    if started.is_err() && !acked {
        store.retract(s.name, &hello);
        if store.get(s.name, "state") == "starting" {
            let _ = store.put(s.name, &[("state", "failed")]);
        }
    }
    started
}

fn bring_up(
    store: &Store,
    s: &Start,
    plan: &Plan,
    hello: &str,
    acked: &mut bool,
) -> Result<String> {
    let (name, codex) = (s.name, s.kind == "codex");
    let (wt, home, transport) = (
        plan.wt.as_path(),
        plan.home.as_path(),
        plan.transport.as_str(),
    );
    let root = store.root.as_ref().map(|r| r.to_string_lossy());
    // The worker's identity: `owl` run anywhere in the worktree finds it.
    let mut config = vec![
        ("agent", name),
        ("lead", s.lead),
        ("task", s.task),
        ("brief", s.brief),
    ];
    if let Some(root) = &root {
        config.push(("root", root));
    }
    store::write_config(wt, &config)?;
    git_exclude(wt, ".owl/");
    let prompt = format!(
        "OWL: You are agent {name} in an owlpost lane. Run: owl lane help worker  and follow it. \
         AGENT={name} LEAD={} TASK={} BRIEF={} DIR=.owl HELLO={hello}. Start with: owl inbox\n",
        s.lead, s.task, s.brief
    );
    fs::write(wt.join(".owl/first-prompt"), prompt)?;

    // One supervisor per root; its lock turns repeat launches into no-ops.
    if let Err(e) = sup::launch(store) {
        eprintln!(
            "warning: no watchdog for this lane: it could not be started ({e}). Run `owl lane super` \
             yourself, in a terminal that stays open"
        );
    }
    let exe = env::current_exe()?;

    // A Codex worker listens through its Stop hook, which must be in place
    // and trusted before Codex reads its hooks at start. Without it the
    // worker is woken as before.
    if codex {
        match hook::install(home, wt, &exe, s.trust) {
            Ok(key) => {
                store.put(name, &[("hook", &key)])?;
            }
            Err(e) => {
                store.put(name, &[("hook", "")])?;
                eprintln!(
                    "warning: {name} gets no Stop hook ({e}); it is woken by its fallback only"
                );
            }
        }
    }

    let t0 = util::now();
    let launch = format!("{} \"$(cat .owl/first-prompt)\"", plan.cmd);
    let mut server = String::new();
    if plan.in_tmux {
        // tmux sessions get the server's environment, not ours: hand the
        // CLI the config the record names, the worker's identity, and a
        // PATH that finds this same binary.
        let path = format!(
            "PATH={}:{}",
            exe.parent().unwrap_or(Path::new("/")).display(),
            env::var("PATH").unwrap_or_default()
        );
        let mut session_env = vec![format!("OWL_AGENT={name}"), path];
        match &root {
            Some(root) => session_env.push(format!("OWL_ROOT={root}")),
            // No root: the session must find the same XDG directories we do.
            None => {
                for var in ["XDG_DATA_HOME", "XDG_STATE_HOME"] {
                    if let Ok(value) = env::var(var) {
                        session_env.push(format!("{var}={value}"));
                    }
                }
            }
        }
        if codex {
            session_env.push(format!("CODEX_HOME={}", home.display()));
        } else if let Ok(dir) = env::var("CLAUDE_CONFIG_DIR") {
            session_env.push(format!("CLAUDE_CONFIG_DIR={dir}"));
        }
        let mut args: Vec<String> = ["new-session", "-d"].map(String::from).to_vec();
        for var in session_env {
            args.extend(["-e".to_string(), var]);
        }
        let (dir, shell) = (wt.to_string_lossy(), format!("bash -c 'exec {launch}'"));
        args.extend(
            [
                "-s",
                name,
                "-c",
                &*dir,
                "-x",
                "220",
                "-y",
                "50",
                shell.as_str(),
            ]
            .map(String::from),
        );
        if tmux::run("", &args.iter().map(String::as_str).collect::<Vec<_>>()).is_none() {
            return Err(Error::Failed(format!(
                "tmux could not start session {name}"
            )));
        }
        // From here on every call names the session's own server: a later
        // caller may sit in another tmux, or in none.
        server = tmux::server_of(name).unwrap_or_default();
        store.put(name, &[("tmux", &server)])?;
        tmux::run(
            &server,
            &["set", "-t", &format!("={name}:"), "remain-on-exit", "on"],
        );
    } else {
        let home_env = if codex {
            format!("CODEX_HOME={} ", home.display())
        } else {
            String::new()
        };
        eprintln!(
            "owl: no tmux for lane {name}: start its worker in any terminal, then this command goes on.\n  \
             cd {} && OWL_AGENT={name} {home_env}{launch}\nWaiting up to 300 s for its hello-ack.",
            wt.display()
        );
    }

    let since = util::stamp(t0);
    let (mut thread, mut ack, mut trust_keys) = (String::new(), None, 0);
    for _ in 0..150 {
        // A dialog can show up late, so check until the hello-ack.
        if plan.in_tmux {
            prompts(store, s, plan, &server, &mut trust_keys)?;
        }
        if codex
            && thread.is_empty()
            && let Some(found) = wake::thread(home, wt, t0)
        {
            store.put(name, &[("thread", &found)])?;
            thread = found;
        }
        if ack.is_none() {
            ack = store
                .inbox_since(s.lead, &since)
                .into_iter()
                .find(|m| m.kind == "hello-ack" && m.re == hello);
        }
        if ack.is_some() && (!codex || !thread.is_empty()) {
            break;
        }
        util::sleep(2);
    }
    let look = if plan.in_tmux {
        format!("look with: tmux attach -t {name}")
    } else {
        "look at its terminal".into()
    };
    let Some(ack) = ack else {
        return Err(Error::Failed(format!(
            "no hello-ack from {name} after 300 s; {look}"
        )));
    };
    *acked = true;
    // The start has used this reply; it is not mail for the lead to read.
    store.mark_read(&ack)?;
    if codex && thread.is_empty() {
        return Err(Error::Failed(format!(
            "no Codex thread found for {}; {look}",
            wt.display()
        )));
    }
    let epoch = ack
        .body()
        .lines()
        .find_map(|l| l.strip_prefix("epoch:"))
        .map_or("", str::trim);
    if !wake::is_epoch(epoch) {
        return Err(Error::Failed(format!(
            "hello-ack {} from {name} has no valid epoch",
            ack.short()
        )));
    }
    store.put(name, &[("epoch", epoch), ("state", "ok")])?;

    // A worker with a Stop hook listens once its turn has ended. The note
    // is sent only then, so that it starts the work through the hook; one
    // sent earlier is read within the handshake's turn, and nothing would
    // start the next one.
    let hooked = !store.get(name, "hook").is_empty();
    let mut listening = false;
    if hooked {
        for _ in 0..util::env_u64("OWL_HOOK_PROOF", 120) {
            if store.listening(name) {
                listening = true;
                break;
            }
            util::sleep(1);
        }
    }
    // Prove the transport: a note woken only through it must get a receipt.
    let note = store.send(&Outgoing {
        from: s.lead,
        to: name,
        kind: Kind::Note,
        re: "",
        task: s.task,
        refs: "",
        quiet: false,
        body: "Transport check: read your inbox; no reply needed.",
    })?;
    // The proof is of the fallback itself, so it is used even while the
    // worker happens to be listening, unless it listens through its hook:
    // then the hook is what is proven. `monitor` has none to use.
    let via = Some(transport).filter(|t| *t != "monitor" && !listening);
    let proven = if listening { "hook" } else { transport };
    let fallback = if listening {
        format!(", fallback {transport}")
    } else {
        String::new()
    };
    for _ in 0..18 {
        let _ = wake::wake(store, name, via, 60);
        for _ in 0..10 {
            if !store.is_unread(name, &note) {
                store.put(
                    name,
                    &[("proven", &format!("{proven} {}", util::iso(util::now())))],
                )?;
                return Ok(format!(
                    "started {name} ({}, task {}, epoch {epoch}, wake {proven} proven{fallback})",
                    s.kind, s.task
                ));
            }
            util::sleep(1);
        }
    }
    Err(Error::Failed(format!(
        "{name} started but {transport} did not deliver within 180 s; {look}"
    )))
}

/// Dialogs the CLI may show before its first turn. The lane's pane is
/// owl-owned, so answering one types into no human's box.
fn prompts(
    store: &Store,
    s: &Start,
    plan: &Plan,
    server: &str,
    trust_keys: &mut u32,
) -> Result<()> {
    let keys = |keys: &[&str]| tmux::send_keys(server, s.name, keys);
    let text = tmux::pane_lines(server, s.name).join("\n");
    let lower = text.to_lowercase();
    if lower.contains("trust this folder") || lower.contains("trust the files") {
        if s.trust {
            // First the option; then Enter, in case the digit only moved
            // the selection.
            keys(&[if *trust_keys == 0 { "1" } else { "Enter" }]);
            *trust_keys += 1;
            util::sleep(2);
            return Ok(());
        }
        stop(store, s.name);
        let root = repo_root(&plan.wt);
        let mut msg = format!(
            "the CLI asks to trust {}, the repository of {}. Start again with --trust to accept it in the \
             lane's own pane",
            root.display(),
            plan.wt.display()
        );
        if s.kind == "codex" {
            msg += &format!(
                ", or add to {}/config.toml:\n[projects.\"{}\"]\ntrust_level = \"trusted\"",
                plan.home.display(),
                root.display()
            );
        }
        return Err(Error::Failed(msg));
    }
    if lower.contains("database is locked") {
        stop(store, s.name);
        return Err(Error::Failed(
            "Codex state is locked: start lanes a few seconds apart".into(),
        ));
    }
    if text.contains("background server") && !text.contains("Ask Codex") {
        keys(&["1"]);
        util::sleep(2);
    }
    Ok(())
}

/// Quit the worker, close its session and end its Codex thread. Returns
/// what it did, one line each.
pub fn stop(store: &Store, name: &str) -> Vec<String> {
    let record = store.record(name);
    let get = |key: &str| store::kv(&record, key);
    let (kind, thread, home, server) = (get("kind"), get("thread"), get("codex_home"), get("tmux"));
    let (key, cwd) = (get("hook"), get("cwd"));
    if store.registered(name) {
        let _ = store.put(name, &[("state", "stopped")]);
    }
    let mut did = Vec::new();
    // Only a session owl started is owl's to close. A record from before
    // owners were written has none, and its session is named after it.
    if get("owner") != "human" && tmux::has_session(server, name) {
        let keys = |keys: &[&str]| tmux::send_keys(server, name, keys);
        keys(&["C-u"]);
        util::sleep(1);
        keys(&["-l", if kind == "claude" { "/exit" } else { "/quit" }]);
        util::sleep(1);
        keys(&["Enter"]);
        util::sleep(2);
        tmux::run(server, &["kill-session", "-t", &format!("={name}")]);
    } else if get("owner") == "human" && !get("lead").is_empty() {
        did.push(format!(
            "  {name} runs in a terminal owl does not own: quit its CLI there"
        ));
    }
    // Closing the pane does not end the thread: the shared Codex server
    // keeps it and would run queued input on it.
    if kind == "codex" && !thread.is_empty() && !home.is_empty() {
        match codex::stop(Path::new(home), thread) {
            Ok(lines) => did.extend(lines.into_iter().map(|l| format!("  {l}"))),
            Err(Error::NoServer) => {} // --no-daemon: nothing kept the thread
            Err(e) => eprintln!("warning: could not end thread {thread} in {home}: {e}"),
        }
    }
    // The worker no longer listens through its hook. Its worktree's copy
    // goes; the repository's entry while no other live lane of it uses the
    // hook, and the trust while none does with the same Codex home. A key
    // names the main checkout's file, so lanes of one repository share its
    // start, whatever place in the file their keys name.
    let file_of = |k: &str| k.rsplit_once(":stop:").map(|(f, _)| f.to_string());
    let users: Vec<String> = store
        .agents()
        .into_iter()
        .filter(|other| {
            other != name
                && !store.get(other, "hook").is_empty()
                && file_of(&store.get(other, "hook")) == file_of(key)
                && !matches!(store.get(other, "state").as_str(), "stopped" | "failed")
        })
        .collect();
    let trust_used = users.iter().any(|u| store.get(u, "codex_home") == home);
    if !key.is_empty() && !home.is_empty() {
        match hook::remove(
            Path::new(home),
            Path::new(cwd),
            key,
            !users.is_empty(),
            trust_used,
        ) {
            Ok(()) => {
                let _ = store.put(name, &[("hook", "")]);
                did.push(if users.is_empty() {
                    format!("  removed its Stop hook and its trust in {home}")
                } else {
                    format!(
                        "  removed its Stop hook; {} still use the repository's",
                        users.join(", ")
                    )
                });
            }
            Err(e) => eprintln!("warning: could not remove the Stop hook of {name}: {e}"),
        }
    }
    // What it had open ends here, also when a lane of its name starts anew
    // (`owl open`). Written last: it may have sent something as it quit.
    if store.registered(name) {
        let _ = store.put(name, &[("since", &util::stamp_now())]);
    }
    did.push(format!("stopped {name}"));
    did
}
