//! owl: durable messages between agents on one machine.

mod codex;
mod error;
mod lane;
mod store;
mod sup;
mod tmux;
mod util;
mod wake;

use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;
use std::{env, fs, io, thread};

use error::{Error, Result};
use store::{Kind, Outgoing, Store};

const USAGE: &str = "\
owl: durable messages between agents on one machine

  owl init <name> [--kind claude|codex] [--wake monitor|codex-queue] [--codex-home <dir>] [--no-bind]
                                      register an agent and bind this directory to it
  owl send <to> [<kind>] [-m <body>] [--re <id>] [--task <t>] [--refs <r>] [--no-wake]
                                      save a message and wake the recipient; prints the id
                                      (the body comes from stdin without -m)
  owl inbox [--peek]                  print my unread mail, oldest first, and mark it read
  owl wait [--timeout <s>]            block until I have unread mail (exit 1 on timeout)
  owl watch                           one line per batch of new mail, forever (Claude: under Monitor)
  owl wake <agent>                    wake an agent about its unread mail (send does this)
  owl status [<id>]                   who I am and what needs fixing; with an id: was it read
  owl log [--task <t>] [--agent <a>] [--full] [-f]
                                      every message in every inbox, oldest first
  owl agent ls | add <name> [k=v ...] | set <name> k=v ... | get <name> <key> | thread <cwd> [<since>]
  owl lane start <name> <worktree> <task> <brief> [--kind codex|claude] [--trust]
                 [--lead <agent>] [--codex-home <dir>] [--no-tmux]
                                      start a worker and prove its wake-up: in its own tmux
                                      session, or with --no-tmux (or no tmux installed) it
                                      prints the command for you to run in any terminal
  owl lane stop <name>                quit the worker, close the session, end its Codex thread
  owl super [stop]                    the watchdog (a lane start launches it)
  owl codex <home> loaded | info <thread> | stop <thread> | others <cwd> <thread|->
  owl help [lead|worker|protocol]

Who am I:  --as <name>, else $OWL_AGENT, else the agent that ran init in this tmux pane,
           else the nearest .owl/config above this directory.
tmux:      optional. Inside tmux, init records the pane from $TMUX and $TMUX_PANE by itself.
Files:     mail in ~/.local/share/owlpost/<agent>/ (a Maildir: new/ unread, cur/ read), records
           and log/owl.log in ~/.local/state/owlpost/; $XDG_DATA_HOME and $XDG_STATE_HOME
           move them. --root <dir>, else $OWL_ROOT, else the config, puts both under one folder.
Kinds:     hello hello-ack question answer fix rebase stop ack done blocked note (default note);
           answer, ack and hello-ack need --re.
Exit:      0 ok, 1 failed, 2 usage, 3 saved but not woken, 4 no Codex server.
Env:       OWL_CODEX, OWL_CLAUDE (the CLI a lane runs), OWL_CODEX_HOME, OWL_WAKE, OWL_BODY_WAIT,
           OWL_TICK, OWL_WAKE_GAP, OWL_NOTIFY, and the watchdog's OWL_SUPER_TICK, OWL_SUSPECT,
           OWL_UNREACHABLE, OWL_REWAKE, OWL_JITTER, OWL_SUPER_IDLE (seconds).
";
/// The worker's instructions travel with the binary, so a lane does not
/// depend on where the repository is checked out.
const LEAD: &str = include_str!("../skills/owlpost/SKILL.md");
const WORKER: &str = include_str!("../skills/owlpost-worker/SKILL.md");
const PROTOCOL: &str = include_str!("../skills/owlpost/references/protocol.md");

/// Options every command takes, before or after the command.
const GLOBAL: [&str; 2] = ["--as", "--root"];

struct Args {
    pos: Vec<String>,
    values: HashMap<String, String>,
    flags: HashSet<String>,
}

impl Args {
    /// `values` take the next argument; `flags` stand alone. Anything else
    /// starting with `-` is refused, so a typo never becomes a message body.
    fn parse(argv: &[String], values: &[&str], flags: &[&str]) -> Result<Args> {
        let mut a = Args {
            pos: Vec::new(),
            values: HashMap::new(),
            flags: HashSet::new(),
        };
        let mut i = 0;
        while i < argv.len() {
            let t = argv[i].as_str();
            if values.contains(&t) || GLOBAL.contains(&t) {
                let v = argv
                    .get(i + 1)
                    .ok_or_else(|| Error::Usage(format!("{t} needs a value")))?;
                a.values.insert(t.to_string(), v.clone());
                i += 1;
            } else if flags.contains(&t) {
                a.flags.insert(t.to_string());
            } else if t.len() > 1 && t.starts_with('-') {
                return Err(Error::Usage(format!("unknown option: {t}")));
            } else {
                a.pos.push(t.to_string());
            }
            i += 1;
        }
        Ok(a)
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    fn flag(&self, key: &str) -> bool {
        self.flags.contains(key)
    }

    fn pos(&self, i: usize, what: &str) -> Result<&str> {
        self.pos
            .get(i)
            .map(String::as_str)
            .ok_or_else(|| Error::Usage(format!("missing {what}")))
    }

    fn at_most(&self, n: usize) -> Result<()> {
        match self.pos.get(n) {
            Some(extra) => Err(Error::Usage(format!("unexpected argument: {extra}"))),
            None => Ok(()),
        }
    }
}

/// Where the state is and who is calling.
struct Ctx {
    store: Store,
    /// The nearest `.owl/config` above the current directory.
    config: Vec<(String, String)>,
    /// The calling agent and where its name came from.
    me: Option<(String, &'static str)>,
}

fn nearest_config() -> Vec<(String, String)> {
    let Ok(mut dir) = env::current_dir() else {
        return Vec::new();
    };
    loop {
        let config = store::read_config(&dir);
        if !config.is_empty() || !dir.pop() {
            return config;
        }
    }
}

/// The agent that ran `init` in this very tmux pane, from this directory
/// or one above. It lets several sessions share a directory: the pane
/// tells them apart where one `.owl/config` cannot.
fn by_pane(store: &Store) -> Option<String> {
    let (server, pane) = tmux::here()?;
    let cwd = env::current_dir().ok()?;
    store.agents().into_iter().find(|agent| {
        let r = store.record(agent);
        let get = |key: &str| store::kv(&r, key);
        get("pane") == pane
            && get("tmux") == server
            && !get("cwd").is_empty()
            && cwd.starts_with(get("cwd"))
            && !matches!(get("state"), "stopped" | "failed")
    })
}

impl Ctx {
    fn new(a: &Args) -> Ctx {
        let config = nearest_config();
        let env_of = |name: &str| env::var(name).ok().filter(|v| !v.is_empty());
        let saved = |key: &str| Some(store::kv(&config, key).to_string()).filter(|v| !v.is_empty());
        let root = a
            .value("--root")
            .map(PathBuf::from)
            .or_else(|| env_of("OWL_ROOT").map(PathBuf::from))
            .or_else(|| saved("root").map(PathBuf::from));
        // One folder when the caller names one; the XDG directories otherwise.
        let store = root.map_or_else(Store::xdg, |r| Store::at(&util::realpath_m(&r)));
        let me = a
            .value("--as")
            .map(|n| (n.to_string(), "--as"))
            .or_else(|| env_of("OWL_AGENT").map(|n| (n, "$OWL_AGENT")))
            .or_else(|| by_pane(&store).map(|n| (n, "this tmux pane")))
            .or_else(|| saved("agent").map(|n| (n, ".owl/config")));
        Ctx { store, config, me }
    }

    fn me(&self) -> Result<&str> {
        let (name, _) = self.me.as_ref().ok_or_else(|| {
            Error::Usage(
                "no agent here: run `owl init <name>` in this directory, or pass --as <name>"
                    .into(),
            )
        })?;
        store::check_name("agent", name)?;
        Ok(name)
    }

    /// My name, with an inbox to read.
    fn my_inbox(&self) -> Result<&str> {
        let me = self.me()?;
        if self.store.has_inbox(me) {
            Ok(me)
        } else {
            Err(Error::Usage(format!(
                "unknown agent: {me} (no mailbox under {})",
                self.store.mail.display()
            )))
        }
    }
}

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            match &e {
                Error::NoServer => {}
                Error::Usage(m) => eprintln!("owl: {m}\n(see: owl help)"),
                e => eprintln!("owl: {e}"),
            }
            ExitCode::from(e.code())
        }
    }
}

fn run(mut argv: Vec<String>) -> Result<u8> {
    // Global options may come first, git style; the command's own parser
    // takes them in any position.
    let mut global = Vec::new();
    while argv.len() >= 2 && GLOBAL.contains(&argv[0].as_str()) {
        global.extend(argv.drain(..2));
    }
    if argv.is_empty() {
        eprint!("{USAGE}");
        return Ok(2);
    }
    let cmd = argv.remove(0);
    argv.extend(global);
    let parse = |values: &[&str], flags: &[&str]| Args::parse(&argv, values, flags);

    match cmd.as_str() {
        "help" | "--help" | "-h" => {
            match argv.first().map(String::as_str) {
                Some("lead") => out!("{}", skill_body(LEAD)),
                Some("worker") => out!("{}", skill_body(WORKER)),
                Some("protocol") => out!("{}", PROTOCOL.trim_end()),
                _ => out!("{}", USAGE.trim_end()),
            }
            Ok(0)
        }
        "version" | "--version" => {
            out!("owl {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        "init" => {
            let a = parse(&["--kind", "--wake", "--codex-home"], &["--no-bind"])?;
            init(&Ctx::new(&a), &a)
        }
        "send" => {
            let a = parse(&["-m", "--re", "--task", "--refs"], &["--no-wake"])?;
            send(&Ctx::new(&a), &a)
        }
        "inbox" => {
            let a = parse(&[], &["--peek"])?;
            inbox(&Ctx::new(&a), &a)
        }
        "wait" => {
            let a = parse(&["--timeout"], &[])?;
            let timeout = match a.value("--timeout") {
                Some(t) => Some(
                    t.parse()
                        .map_err(|_| Error::Usage(format!("bad --timeout: {t}")))?,
                ),
                None => None,
            };
            a.at_most(0)?;
            watch(&Ctx::new(&a), true, timeout)
        }
        "watch" => {
            let a = parse(&[], &[])?;
            a.at_most(0)?;
            watch(&Ctx::new(&a), false, None)
        }
        "wake" => {
            let a = parse(&[], &[])?;
            a.at_most(1)?;
            let gap = util::env_u64("OWL_WAKE_GAP", 120);
            out!(
                "{}",
                wake::wake(&Ctx::new(&a).store, a.pos(0, "<agent>")?, None, gap)?
            );
            Ok(0)
        }
        "status" => {
            let a = parse(&[], &[])?;
            a.at_most(1)?;
            let ctx = Ctx::new(&a);
            match a.pos.first() {
                Some(id) => message_status(&ctx.store, id),
                None => status(
                    &ctx.store,
                    ctx.me.as_ref().map(|(name, from)| (name.as_str(), *from)),
                ),
            }
        }
        "log" => {
            let a = parse(&["--task", "--agent"], &["--full", "-f"])?;
            a.at_most(0)?;
            log(&Ctx::new(&a).store, &a)
        }
        "agent" => {
            let a = parse(&[], &[])?;
            agent(&Ctx::new(&a).store, &a)
        }
        "lane" => {
            let a = parse(
                &["--lead", "--kind", "--codex-home"],
                &["--trust", "--no-tmux"],
            )?;
            lane(&Ctx::new(&a), &a)
        }
        "super" => {
            let a = parse(&[], &[])?;
            a.at_most(1)?;
            let store = Ctx::new(&a).store;
            match a.pos.first().map(String::as_str) {
                None => sup::run(&store)?,
                Some("stop") => out!("{}", sup::stop(&store)?),
                Some(other) => return Err(Error::Usage(format!("unknown super command: {other}"))),
            }
            Ok(0)
        }
        "codex" => codex_cmd(&parse(&[], &[])?),
        other => Err(Error::Usage(format!("unknown command: {other}"))),
    }
}

/// A skill without its front matter, which is for the CLI that loads it,
/// not for a reader.
fn skill_body(skill: &str) -> &str {
    skill
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---\n"))
        .map_or(skill, |(_, body)| body)
        .trim()
}

fn one_of(what: &str, value: &str, allowed: &[&str]) -> Result<()> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(Error::Usage(format!(
            "bad {what}: {value} ({})",
            allowed.join(" or ")
        )))
    }
}

/// Register an agent and bind the current directory to it. Running it
/// again keeps what was chosen before; only the options given change.
fn init(ctx: &Ctx, a: &Args) -> Result<u8> {
    let name = a.pos(0, "<name>")?;
    a.at_most(1)?;
    store::check_name("agent", name)?;
    let store = &ctx.store;
    let cwd = env::current_dir()?;
    // `--no-bind` claims neither the directory nor the pane: a subagent
    // shares both with the session that spawned it.
    let no_bind = a.flag("--no-bind");
    let here = if no_bind { None } else { tmux::here() };
    let bound = store::read_config(&cwd);
    let bound = store::kv(&bound, "agent");
    let taken = !bound.is_empty()
        && bound != name
        && store.registered(bound)
        && !matches!(store.get(bound, "state").as_str(), "stopped" | "failed");
    // A directory names one agent. A second session in it is told apart
    // by its tmux pane; outside tmux it has to say who it is on each call.
    let bind = !no_bind && !(taken && here.is_some());
    if bind && taken {
        return Err(Error::Usage(format!(
            "this directory is bound to agent {bound}. For a second agent here: `owl init {name} --no-bind`, \
             then pass --as {name} (or OWL_AGENT={name}) on each call. A separate session in its own tmux \
             pane needs neither"
        )));
    }
    let known = store.registered(name);
    if known && store.get(name, "owner") == "owl" {
        return Err(Error::Usage(format!(
            "{name} is a lane worker; `owl lane start` owns its record"
        )));
    }

    let mut set: Vec<(&str, String)> = Vec::new();
    let kind = a
        .value("--kind")
        .map_or_else(|| store.get(name, "kind"), String::from);
    let kind = if kind.is_empty() {
        "claude".to_string()
    } else {
        kind
    };
    one_of("--kind", &kind, &["claude", "codex"])?;
    if !known || a.value("--kind").is_some() {
        set.push(("kind", kind.clone()));
    }
    // A human may type in this agent's pane, so it is never woken by keys.
    match a.value("--wake") {
        Some(w) => {
            one_of("--wake", w, &["monitor", "codex-queue"])?;
            set.push(("wake", w.to_string()));
        }
        None if !known || a.value("--kind").is_some() => {
            set.push((
                "wake",
                if kind == "codex" {
                    "codex-queue"
                } else {
                    "monitor"
                }
                .to_string(),
            ));
        }
        None => {}
    }
    if !known {
        set.push(("owner", "human".to_string()));
    }
    // Where this session runs is a fact, not a choice: its directory, its
    // tmux pane (none outside tmux) and its Codex thread are looked up
    // every time.
    set.push(("cwd", cwd.to_string_lossy().into_owned()));
    let (server, pane) = here.clone().unwrap_or_default();
    for other in store.agents() {
        // This pane hosts one agent: whoever registered from it before is gone.
        let r = store.record(&other);
        let get = |key: &str| store::kv(&r, key);
        if other != name
            && !pane.is_empty()
            && get("pane") == pane
            && get("tmux") == server
            && get("owner") != "owl"
        {
            store.put(&other, &[("pane", ""), ("tmux", "")])?;
        }
    }
    set.push(("pane", pane));
    set.push(("tmux", server));
    if kind == "codex" {
        let home = a
            .value("--codex-home")
            .map(String::from)
            .or_else(|| Some(store.get(name, "codex_home")).filter(|h| !h.is_empty()))
            .or_else(|| env::var("CODEX_HOME").ok())
            .map_or_else(|| util::home().join(".codex"), PathBuf::from);
        let real = fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone());
        match lane::thread(&home, &real, util::now().saturating_sub(86_400)) {
            Some(thread) => set.push(("thread", thread)),
            None => eprintln!(
                "owl: no Codex thread found for {} in {}: `codex queue` cannot reach {name} until \
                 `owl init {name} --kind codex` runs inside its Codex session",
                real.display(),
                home.display()
            ),
        }
        set.push(("codex_home", home.to_string_lossy().into_owned()));
    }
    let pairs: Vec<(&str, &str)> = set.iter().map(|(k, v)| (*k, v.as_str())).collect();
    store.put(name, &pairs)?;

    if bind {
        // A root the caller chose is remembered; the XDG default needs no note.
        let root = store.root.as_ref().map(|r| r.to_string_lossy());
        let mut config = vec![("agent", name)];
        if let Some(root) = &root {
            config.push(("root", root));
        }
        store::write_config(&cwd, &config)?;
        lane::git_exclude(&cwd);
    }
    let from = match (bind, here) {
        (true, _) => ".owl/config",
        (false, Some(_)) => "this tmux pane",
        (false, None) => "--as or $OWL_AGENT on each call",
    };
    status(store, Some((name, from)))
}

/// The body from stdin. A terminal is refused and a stdin that stays
/// silent times out, so a call without a heredoc does not hang.
fn read_body() -> Result<String> {
    let hint = "pass -m <text>, or the body on stdin with a heredoc";
    if io::stdin().is_terminal() {
        return Err(Error::Usage(format!("no body: {hint}")));
    }
    let wait = util::env_u64("OWL_BODY_WAIT", 10);
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let (mut first, mut body) = ([0u8; 1], Vec::new());
        let n = stdin.read(&mut first).unwrap_or(0);
        // The first byte (or the end of input) shows a writer is there;
        // after that it may take as long as it needs.
        let _ = tx.send(None);
        body.extend_from_slice(&first[..n]);
        let _ = stdin.read_to_end(&mut body);
        let _ = tx.send(Some(body));
    });
    rx.recv_timeout(Duration::from_secs(wait))
        .map_err(|_| Error::Usage(format!("no body on stdin after {wait} s: {hint}")))?;
    let body = rx.recv().ok().flatten().unwrap_or_default();
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Save a message, then wake the recipient. The message is what counts:
/// once it is saved the exit code is 0, and a wake-up that did not get
/// through is a line on stderr (the watchdog wakes again).
fn send(ctx: &Ctx, a: &Args) -> Result<u8> {
    let to = a.pos(0, "<to>")?;
    let kind = Kind::parse(a.pos.get(1).map_or("note", String::as_str))?;
    a.at_most(2)?;
    let me = ctx.me()?;
    let body = match a.value("-m") {
        Some(body) => body.to_string(),
        None => read_body()?,
    };
    // A lane worker's mail belongs to its task unless it says otherwise.
    let own_task = if store::kv(&ctx.config, "agent") == me {
        store::kv(&ctx.config, "task")
    } else {
        ""
    };
    let id = ctx.store.send(&Outgoing {
        from: me,
        to,
        kind,
        re: a.value("--re").unwrap_or(""),
        task: a.value("--task").unwrap_or(own_task),
        refs: a.value("--refs").unwrap_or(""),
        body: &body,
    })?;
    out!("{id}");
    if !a.flag("--no-wake") {
        match wake::wake(&ctx.store, to, None, util::env_u64("OWL_WAKE_GAP", 120)) {
            Ok(how) => eprintln!("{how}"),
            Err(e) => eprintln!("owl: saved {id}, but {to} was not woken: {e}"),
        }
    }
    Ok(0)
}

/// Print my unread messages, oldest first, then mark them read. A message
/// moves to `cur/` only after it was printed, so a crash in between means
/// a re-read, never a lost message.
fn inbox(ctx: &Ctx, a: &Args) -> Result<u8> {
    a.at_most(0)?;
    let me = ctx.my_inbox()?;
    for m in ctx.store.unread(me) {
        out!("==> {}", m.name);
        out!("{}", m.raw.trim_end_matches('\n'));
        if !a.flag("--peek") {
            ctx.store.mark_read(&m)?;
        }
    }
    Ok(0)
}

/// Report new unread mail: one line per batch, each message once. `once`
/// returns at the first batch (`owl wait`). Every tick writes the watch
/// heartbeat, which is how others know this agent can be woken.
fn watch(ctx: &Ctx, once: bool, timeout: Option<u64>) -> Result<u8> {
    let me = ctx.my_inbox()?;
    let beat = ctx.store.heartbeat(me);
    let (tick, start) = (util::env_u64("OWL_TICK", 1), util::now());
    let mut told = HashSet::new();
    loop {
        fs::write(&beat, format!("{}\n", util::now()))?;
        // Unread mail already there at start is reported too, so a
        // re-armed watch catches up.
        let new: Vec<String> = ctx
            .store
            .unread(me)
            .iter()
            .filter(|m| told.insert(m.id.clone()))
            .map(|m| format!("{} {} {}", m.from, m.kind, m.short()))
            .collect();
        if !new.is_empty() {
            out!("inbox {me}: {} new ({})", new.len(), new.join(", "));
            if once {
                return Ok(0);
            }
        }
        if let Some(limit) = timeout
            && util::now() - start >= limit
        {
            out!("inbox {me}: nothing new after {limit} s");
            return Ok(1);
        }
        util::sleep(tick);
    }
}

/// Who I am, where the state is, and what stands between me and my mail.
fn status(store: &Store, me: Option<(&str, &str)>) -> Result<u8> {
    let fresh = if store.mail.is_dir() {
        ""
    } else {
        "  (nothing here yet: `owl init <name>` creates it)"
    };
    out!("mail    {}{fresh}", store.mail.display());
    out!("state   {}", store.state.display());
    match me {
        None => out!("agent   none: run `owl init <name>` in this directory, or pass --as <name>"),
        Some((me, from)) if !store.registered(me) => {
            out!(
                "agent   {me} (from {from}) is not registered under this root: run `owl init {me}`"
            );
        }
        Some((me, from)) => {
            let get = |key: &str| store.get(me, key);
            out!(
                "agent   {me} (from {from}): {}, wake {}",
                get("kind"),
                get("wake")
            );
            let unread = store.unread(me).len();
            out!(
                "unread  {unread}{}",
                if unread > 0 {
                    "  (read with `owl inbox`)"
                } else {
                    ""
                }
            );
            match get("wake").as_str() {
                "monitor" => {
                    let beat = store.last_beat(me);
                    let age = util::now().saturating_sub(beat);
                    if age < 30 {
                        out!("watch   running ({age} s ago)");
                    } else {
                        let last = if beat == 0 {
                            "never".to_string()
                        } else {
                            util::iso(beat)
                        };
                        out!(
                            "watch   not running (last heartbeat {last}): nothing wakes {me}. Start `owl watch` \
                             under Monitor, or block on `owl wait`"
                        );
                    }
                }
                "codex-queue" if get("thread").is_empty() => {
                    out!(
                        "wake    no Codex thread recorded: run `owl init {me} --kind codex` inside the session"
                    );
                }
                "tmux" if !wake::is_epoch(&get("epoch")) => {
                    out!(
                        "wake    no epoch yet: the handshake of `owl lane start` has not finished"
                    );
                }
                _ => {}
            }
            for lane in store.agents() {
                let r = store.record(&lane);
                let get = |key: &str| store::kv(&r, key);
                if get("lead") == me && get("state") != "stopped" {
                    let health = Some(get("health")).filter(|h| !h.is_empty()).unwrap_or("-");
                    out!(
                        "lane    {lane}: {} (health {health}), task {}, {} unread",
                        get("state"),
                        get("task"),
                        store.unread(&lane).len()
                    );
                }
            }
        }
    }
    let pid = fs::read_to_string(store.state.join("super.pid")).unwrap_or_default();
    if !pid.trim().is_empty() && Path::new("/proc").join(pid.trim()).exists() {
        out!("super   running (pid {})", pid.trim());
    } else {
        out!("super   not running (a lane start launches it)");
    }
    Ok(0)
}

/// Whether one message was read, without reading it.
fn message_status(store: &Store, id: &str) -> Result<u8> {
    let found = store.find(id);
    let [m] = found.as_slice() else {
        return Err(Error::Usage(match found.len() {
            0 => format!("no message with id {id}"),
            n => format!("{id} matches {n} messages: give more of the id"),
        }));
    };
    let state = m
        .read_at()
        .map_or("unread".to_string(), |at| format!("read {}", util::iso(at)));
    out!("{} {} -> {} {}: {state}", m.id, m.from, m.to, m.kind);
    Ok(0)
}

/// One line each: `<utc> <from> -> <to> <kind> <id8> [<task>] <first body line>`.
fn log(store: &Store, a: &Args) -> Result<u8> {
    let (task, agent) = (a.value("--task"), a.value("--agent"));
    let mut shown = HashSet::new();
    loop {
        for path in store.all_paths() {
            if !shown.insert(path.clone()) {
                continue;
            }
            let Some(m) = store.read(&path) else { continue };
            if task.is_some_and(|t| m.task != t) || agent.is_some_and(|a| m.from != a && m.to != a)
            {
                continue;
            }
            if a.flag("--full") {
                out!("==> {}", path.display());
                out!("{}", m.raw.trim_end_matches('\n'));
                continue;
            }
            let first = m
                .body()
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("");
            let first: String = first.chars().take(100).collect();
            let task = if m.task.is_empty() {
                String::new()
            } else {
                format!(" [{}]", m.task)
            };
            let at = m.name.split('.').next().unwrap_or("");
            out!(
                "{at} {} -> {} {} {}{task} {first}",
                m.from,
                m.to,
                m.kind,
                m.short()
            );
        }
        if !a.flag("-f") {
            return Ok(0);
        }
        util::sleep(2);
    }
}

fn agent(store: &Store, a: &Args) -> Result<u8> {
    let verb = a.pos(0, "an agent command: ls, add, set, get or thread")?;
    if verb == "ls" {
        a.at_most(1)?;
        for name in store.agents() {
            let r = store.record(&name);
            let get = |key: &str| {
                Some(store::kv(&r, key))
                    .filter(|v| !v.is_empty())
                    .unwrap_or("-")
            };
            out!(
                "{name}  {} wake={} state={} lead={} task={} unread={}",
                get("kind"),
                get("wake"),
                get("state"),
                get("lead"),
                get("task"),
                store.unread(&name).len()
            );
        }
        return Ok(0);
    }
    if verb == "thread" {
        a.at_most(3)?;
        let cwd = a.pos(1, "<cwd>")?;
        let cwd =
            fs::canonicalize(cwd).map_err(|_| Error::Usage(format!("no such directory: {cwd}")))?;
        let since = match a.pos.get(2) {
            Some(s) => s
                .parse()
                .map_err(|_| Error::Usage(format!("bad <since>: {s}")))?,
            // A live session keeps writing its rollout, so a day is plenty.
            None => util::now().saturating_sub(86_400),
        };
        let home =
            env::var_os("CODEX_HOME").map_or_else(|| util::home().join(".codex"), PathBuf::from);
        return match lane::thread(&home, &cwd, since) {
            Some(id) => {
                out!("{id}");
                Ok(0)
            }
            None => Ok(1),
        };
    }
    let name = a.pos(1, "<name>")?;
    store::check_name("agent", name)?;
    let unknown = || Error::Usage(format!("unknown agent: {name}"));
    let pairs = || -> Result<Vec<(&str, &str)>> {
        a.pos[2..]
            .iter()
            .map(|kv| {
                kv.split_once('=')
                    .ok_or_else(|| Error::Usage(format!("bad key=value: {kv}")))
            })
            .collect()
    };
    match verb {
        "add" => store.put(name, &pairs()?)?,
        "set" => {
            if !store.registered(name) {
                return Err(unknown());
            }
            if a.pos.len() < 3 {
                return Err(Error::Usage("set needs key=value".into()));
            }
            store.put(name, &pairs()?)?;
        }
        "get" => {
            a.at_most(3)?;
            let key = a.pos(2, "<key>")?;
            if !store.registered(name) {
                return Err(unknown());
            }
            if let Some((_, value)) = store.record(name).iter().find(|(k, _)| k == key) {
                out!("{value}");
            }
        }
        other => return Err(Error::Usage(format!("unknown agent command: {other}"))),
    }
    Ok(0)
}

fn lane(ctx: &Ctx, a: &Args) -> Result<u8> {
    match a.pos(0, "a lane command: start or stop")? {
        "start" => {
            a.at_most(5)?;
            let lead = match a.value("--lead") {
                Some(lead) => lead,
                None => ctx.me()?,
            };
            let started = lane::start(
                &ctx.store,
                &lane::Start {
                    name: a.pos(1, "<name>")?,
                    worktree: a.pos(2, "<worktree>")?,
                    task: a.pos(3, "<task>")?,
                    brief: a.pos(4, "<brief>")?,
                    lead,
                    kind: a.value("--kind").unwrap_or("codex"),
                    trust: a.flag("--trust"),
                    codex_home: a.value("--codex-home"),
                    no_tmux: a.flag("--no-tmux"),
                },
            )?;
            out!("{started}");
        }
        "stop" => {
            a.at_most(2)?;
            let name = a.pos(1, "<name>")?;
            store::check_name("agent", name)?;
            for line in lane::stop(&ctx.store, name) {
                out!("{line}");
            }
        }
        other => return Err(Error::Usage(format!("unknown lane command: {other}"))),
    }
    Ok(0)
}

fn codex_cmd(a: &Args) -> Result<u8> {
    let home = PathBuf::from(a.pos(0, "<codex home>")?);
    match (
        a.pos(1, "a codex command: loaded, info, stop or others")?,
        a.pos.len(),
    ) {
        ("loaded", 2) => {
            for id in codex::Server::connect(&home)?.loaded()? {
                out!("{id}");
            }
        }
        ("info", 3) => {
            let t = codex::Server::connect(&home)?.info(&a.pos[2])?;
            out!(
                "{} {} {} {}",
                t.cwd,
                t.parent.as_deref().unwrap_or("-"),
                t.status,
                t.queued()
            );
        }
        ("stop", 3) => {
            for line in codex::stop(&home, &a.pos[2])? {
                out!("{line}");
            }
        }
        ("others", 4) => {
            for o in codex::others(&home, Path::new(&a.pos[2]), &a.pos[3])? {
                out!("{} {} {}", o.id, o.status, o.queued);
            }
        }
        (verb, _) => return Err(Error::Usage(format!("bad codex command: {verb}"))),
    }
    Ok(0)
}
