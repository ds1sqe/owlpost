//! owl: durable messages between agents on one machine.

mod codex;
mod error;
mod help;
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
use store::{Kind, Message, Outgoing, Store};

/// The guides travel with the binary, so a lane does not depend on where
/// the repository is checked out.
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
                    .ok_or_else(|| Error::Syntax(format!("{t} needs a value")))?;
                a.values.insert(t.to_string(), v.clone());
                i += 1;
            } else if flags.contains(&t) {
                a.flags.insert(t.to_string());
            } else if t.len() > 1 && t.starts_with('-') {
                return Err(Error::Syntax(format!("unknown option: {t}")));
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
            .ok_or_else(|| Error::Syntax(format!("missing {what}")))
    }

    fn at_most(&self, n: usize) -> Result<()> {
        match self.pos.get(n) {
            Some(extra) => Err(Error::Syntax(format!("unexpected argument: {extra}"))),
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

/// Where mail and state are: `--root`, else `$OWL_ROOT`, else `root:` in
/// the config; one folder then, the XDG directories otherwise.
fn open_store(flag: Option<&str>, config: &[(String, String)]) -> Store {
    let root = flag
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("OWL_ROOT")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| {
            Some(store::kv(config, "root"))
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        });
    root.map_or_else(Store::xdg, |r| Store::at(&util::realpath_m(&r)))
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
        let store = open_store(a.value("--root"), &config);
        let me = a
            .value("--as")
            .map(|n| (n.to_string(), "the command line"))
            .or_else(|| env_of("OWL_AGENT").map(|n| (n, "$OWL_AGENT")))
            .or_else(|| by_pane(&store).map(|n| (n, "this tmux pane")))
            .or_else(|| saved("agent").map(|n| (n, ".owl/config")));
        Ctx { store, config, me }
    }

    fn me(&self) -> Result<&str> {
        let (name, _) = self.me.as_ref().ok_or_else(|| {
            Error::Usage(
                "no agent here: run `owl init` in this directory, or say an agent's name first: `owl <name> ...`"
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
                "{me} is not an agent yet (no mailbox under {}): run `owl init {me} --no-bind` first",
                self.store.mail.display()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::glob;

    #[test]
    fn a_star_is_any_run_of_characters() {
        assert!(
            glob("reovim-*", "reovim-ux-b-r4") && glob("*", "x") && glob("*-r4", "reovim-ux-b-r4")
        );
        assert!(glob("a*b*c", "a-b-b-c") && glob("exact", "exact"));
        assert!(
            !glob("reovim-*", "owlpost-master")
                && !glob("a*b", "ab-c")
                && !glob("exact", "exactly")
        );
    }
}

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            match &e {
                Error::NoServer => {}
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
    // `owl <agent> <command>` is the short way to say --as. An agent that
    // shares its pane and directory with others (a subagent) has nothing
    // else to be told apart by, so its name travels with each call. Only
    // the name of an agent that exists is read this way: a mistyped
    // command must not turn into somebody.
    let said = |flag: &str| global.iter().chain(&argv).position(|a| a == flag);
    if argv.len() >= 2 && !is_command(&argv[0]) && is_command(&argv[1]) && said("--as").is_none() {
        let name = &argv[0];
        let root = said("--root").and_then(|at| global.iter().chain(&argv).nth(at + 1));
        let store = open_store(root.map(String::as_str), &nearest_config());
        if store::check_name("agent", name).is_err()
            || !(store.registered(name) || store.has_inbox(name))
        {
            return Err(match help::nearest(name, &[]) {
                Some(near) => {
                    Error::Syntax(format!("unknown command: {name} (did you mean `{near}`?)"))
                }
                None => Error::Syntax(format!(
                    "{name} is neither a command nor an agent here (see: owl help, owl ls). \
                     To become it: `owl init {name} --no-bind`"
                )),
            });
        }
        global.extend(["--as".to_string(), argv.remove(0)]);
    }
    if argv.is_empty() {
        eprintln!("{}", help::OVERVIEW);
        return Ok(2);
    }
    let cmd = argv.remove(0);
    if matches!(cmd.as_str(), "help" | "--help" | "-h") {
        return show_help(argv.first().map(String::as_str));
    }
    let known = help::command(&cmd);
    if let Some(c) = known
        && matches!(argv.first().map(String::as_str), Some("--help" | "-h"))
    {
        out!("{}", help::page(c));
        return Ok(0);
    }
    argv.extend(global);
    // A command line that could not be read gets its synopsis back, so the
    // fix is on screen.
    dispatch(&cmd, &argv).map_err(|e| match (e, known) {
        (Error::Syntax(m), Some(c)) => Error::Syntax(format!(
            "{m}\nusage: {}\n(more: owl help {})",
            c.usage, c.name
        )),
        (e, _) => e,
    })
}

fn is_command(word: &str) -> bool {
    help::command(word).is_some() || matches!(word, "help" | "version")
}

/// An agent may not be called like a command, or `owl <agent> <command>`
/// could not be read. `owl` itself is the watchdog's name.
fn check_free(name: &str) -> Result<()> {
    if is_command(name) || matches!(name, "owl" | "all") {
        return Err(Error::Usage(format!(
            "{name} is an owl word and cannot be an agent's name"
        )));
    }
    store::check_name("agent", name)
}

fn show_help(topic: Option<&str>) -> Result<u8> {
    match topic {
        None => out!("{}", help::OVERVIEW),
        Some("lead") => out!("{}", skill_body(LEAD)),
        Some("worker") => out!("{}", skill_body(WORKER)),
        Some("protocol") => out!("{}", PROTOCOL.trim_end()),
        Some("files") => out!("{}", help::FILES),
        Some("env") => out!("{}", help::ENV),
        Some("names") => out!("{}", help::NAMES),
        Some("plumbing") => out!("{}", help::PLUMBING),
        Some(name) => match help::command(name) {
            Some(c) => out!("{}", help::page(c)),
            None => return Err(unknown("help topic", name)),
        },
    }
    Ok(0)
}

/// The guides `owl help <topic>` prints, besides the command pages.
const TOPICS: [&str; 7] = [
    "lead", "worker", "protocol", "files", "env", "names", "plumbing",
];

fn unknown(what: &str, name: &str) -> Error {
    let topics: &[&str] = if what == "command" { &[] } else { &TOPICS };
    Error::Syntax(match help::nearest(name, topics) {
        Some(near) => format!("unknown {what}: {name} (did you mean `{near}`?)"),
        None => format!("unknown {what}: {name} (see: owl help)"),
    })
}

fn dispatch(cmd: &str, argv: &[String]) -> Result<u8> {
    let parse = |values: &[&str], flags: &[&str]| Args::parse(argv, values, flags);
    match cmd {
        "version" | "--version" => {
            out!("owl {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        "init" => {
            let a = parse(
                &["--kind", "--wake", "--codex-home", "--wait"],
                &["--no-bind"],
            )?;
            init(&Ctx::new(&a), &a)
        }
        "send" => {
            let a = parse(&["-m", "--re", "--task", "--refs"], &["--no-wake"])?;
            send(&Ctx::new(&a), &a)
        }
        "reply" => {
            let a = parse(&["-m", "--task", "--refs"], &["--no-wake"])?;
            reply(&Ctx::new(&a), &a)
        }
        "inbox" => {
            let a = parse(&[], &["--peek", "-w", "--wait"])?;
            inbox(&Ctx::new(&a), &a)
        }
        "ls" => {
            let a = parse(&[], &["-a"])?;
            a.at_most(0)?;
            list(&Ctx::new(&a).store, a.flag("-a"))
        }
        "rm" => {
            let a = parse(&[], &[])?;
            a.at_most(1)?;
            remove(&Ctx::new(&a).store, a.pos(0, "<name>")?)?;
            Ok(0)
        }
        "wait" => {
            let a = parse(&["--timeout"], &[])?;
            a.at_most(0)?;
            let ctx = Ctx::new(&a);
            let limit = wait_limit(&ctx, a.value("--timeout"))?;
            watch(&ctx, Watch::Once, limit)
        }
        "watch" => {
            let a = parse(&[], &[])?;
            a.at_most(0)?;
            watch(&Ctx::new(&a), Watch::Forever, None)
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
            let a = parse(&[], &["-a"])?;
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
                Some(other) => {
                    return Err(Error::Syntax(format!("unknown super command: {other}")));
                }
            }
            Ok(0)
        }
        "codex" => codex_cmd(&parse(&[], &[])?),
        other => Err(unknown("command", other)),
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
        Err(Error::Syntax(format!(
            "bad {what}: {value} ({})",
            allowed.join(" or ")
        )))
    }
}

/// Register an agent and bind the current directory to it. Running it
/// again keeps what was chosen before; only the options given change.
fn init(ctx: &Ctx, a: &Args) -> Result<u8> {
    a.at_most(1)?;
    let store = &ctx.store;
    let cwd = env::current_dir()?;
    // `--no-bind` claims neither the directory nor the pane: a subagent
    // shares both with the session that spawned it.
    let no_bind = a.flag("--no-bind");
    let here = if no_bind { None } else { tmux::here() };
    let bound = store::read_config(&cwd);
    let bound = store::kv(&bound, "agent");
    // Without a name: the agent this directory already has, else one made
    // from where we are, <repo>-<worktree>.
    let derived;
    let name = match a.pos.first() {
        Some(name) => name.as_str(),
        None if no_bind => return Err(Error::Syntax("--no-bind needs a name".into())),
        // `owl bob init` could mean bob or this directory's agent.
        None if a.value("--as").is_some() => {
            return Err(Error::Syntax(
                "write the name after init: `owl init <name>`".into(),
            ));
        }
        None if bound.is_empty() => {
            derived = lane::default_name(&cwd, "");
            if store::check_name("agent", &derived).is_err() {
                return Err(Error::Usage(format!(
                    "no name can be made from {}: give one, `owl init <name>`",
                    cwd.display()
                )));
            }
            // A name made up here must not turn this session into an agent
            // that lives somewhere else.
            let home = store.get(&derived, "cwd");
            if store.registered(&derived) && Path::new(&home) != cwd {
                return Err(Error::Usage(format!(
                    "{derived} already exists, registered in {home}. To be that agent here: \
                     `owl init {derived}`. For another agent: `owl init <name>`"
                )));
            }
            &derived
        }
        None => {
            let pane = store.get(bound, "pane");
            if here
                .as_ref()
                .is_some_and(|(_, mine)| !pane.is_empty() && pane != *mine)
            {
                return Err(Error::Usage(format!(
                    "this directory is bound to agent {bound}, which registered from another tmux pane. \
                     A second session here needs its own name: `owl init <name>`. To move {bound} to \
                     this pane: `owl init {bound}`"
                )));
            }
            bound
        }
    };
    check_free(name)?;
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
    set.push(("state", String::new()));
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
    if let Some(wait) = a.value("--wait") {
        wait.parse::<u64>()
            .map_err(|_| Error::Syntax(format!("bad --wait: {wait}")))?;
        set.push(("wait", wait.to_string()));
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
        (false, None) => "its name, said first on each call",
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
/// The one message an id, or the start of one, names. Listings show the
/// first eight characters of an id, so that much is enough.
fn the_message(store: &Store, id: &str, mine: &str) -> Result<Message> {
    let mut found = copies(store, id)?;
    // A broadcast lies in several mailboxes under one id: my copy is the
    // one I mean.
    let copy = found.iter().position(|m| m.to == mine).unwrap_or(0);
    Ok(found.swap_remove(copy))
}

/// Every copy of the one message `id` names: one, or for a broadcast one
/// per mailbox.
fn copies(store: &Store, id: &str) -> Result<Vec<Message>> {
    let found = if id.is_empty() {
        Vec::new()
    } else {
        store.find(id)
    };
    let ids: HashSet<&str> = found.iter().map(|m| m.id.as_str()).collect();
    match ids.len() {
        1 => Ok(found),
        0 => Err(Error::Usage(format!("no message with id {id:?}"))),
        n => Err(Error::Usage(format!(
            "{id} matches {n} messages: give more of the id"
        ))),
    }
}

/// How long ago an agent last listened for its mail. `None`: it never has
/// to, something else wakes it. `Some(None)`: it should, and never did.
fn unseen(store: &Store, name: &str) -> Option<Option<u64>> {
    match store.last_beat(name) {
        0 => (store.get(name, "wake") == "monitor").then_some(None),
        beat => Some(Some(util::now().saturating_sub(beat))),
    }
}

/// Gone: a lane that was stopped or has failed, and an agent that only its
/// own listening wakes, when it has not listened for an hour. Nothing of a
/// gone agent is deleted.
fn gone(store: &Store, name: &str) -> bool {
    matches!(store.get(name, "state").as_str(), "stopped" | "failed")
        || (store.get(name, "wake") == "monitor"
            && matches!(unseen(store, name), Some(Some(age)) if age > 3600))
}

/// `*` stands for any run of characters; nothing else is special.
fn glob(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = name.strip_prefix(parts.next().unwrap_or("")) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// The mailboxes an address names: one agent's, or for a broadcast (`all`,
/// or a pattern such as `reovim-*`) those of everyone here but me.
fn recipients(store: &Store, to: &str, me: &str) -> Result<Vec<String>> {
    if to != "all" && !to.contains('*') {
        return Ok(vec![to.to_string()]);
    }
    let here: Vec<String> = store
        .agents()
        .into_iter()
        .filter(|name| name != me && (to == "all" || glob(to, name)) && !gone(store, name))
        .collect();
    if here.is_empty() {
        return Err(Error::Usage(format!(
            "nobody here matches {to} (see: owl ls)"
        )));
    }
    Ok(here)
}

fn send(ctx: &Ctx, a: &Args) -> Result<u8> {
    let to = a.pos(0, "<to>")?;
    let kind = Kind::parse(a.pos.get(1).map_or("note", String::as_str))?;
    a.at_most(2)?;
    let me = ctx.me()?;
    let re = a
        .value("--re")
        .map(|id| the_message(&ctx.store, id, me))
        .transpose()?;
    post(ctx, a, to, kind, re.as_ref())
}

/// Answer a message: its sender, its task and the kind of the answer
/// follow from the message.
fn reply(ctx: &Ctx, a: &Args) -> Result<u8> {
    let m = the_message(&ctx.store, a.pos(0, "<id>")?, ctx.me()?)?;
    a.at_most(2)?;
    if m.to != ctx.me()? {
        return Err(Error::Usage(format!(
            "{} was sent to {}, not to you",
            m.short(),
            m.to
        )));
    }
    let kind = match a.pos.get(1) {
        Some(kind) => Kind::parse(kind)?,
        None => match m.kind.as_str() {
            "question" => Kind::Answer,
            "hello" => Kind::HelloAck,
            "answer" | "fix" | "rebase" | "stop" => Kind::Ack,
            _ => Kind::Note,
        },
    };
    post(ctx, a, &m.from, kind, Some(&m))
}

/// Save one message from me and wake who it is for: one agent, or with a
/// broadcast address everyone it names.
fn post(ctx: &Ctx, a: &Args, to: &str, kind: Kind, re: Option<&Message>) -> Result<u8> {
    // A sender without a mailbox could not be answered.
    let me = ctx.my_inbox()?;
    let boxes = recipients(&ctx.store, to, me)?;
    let body = match a.value("-m") {
        Some(body) => body.to_string(),
        None => read_body()?,
    };
    // A lane worker's mail belongs to its task, and an answer to the task
    // of what it answers, unless --task says otherwise.
    let own_task = if store::kv(&ctx.config, "agent") == me {
        store::kv(&ctx.config, "task")
    } else {
        ""
    };
    let task = re
        .map(|m| m.task.as_str())
        .filter(|t| !t.is_empty())
        .unwrap_or(own_task);
    let id = ctx.store.cast(
        &Outgoing {
            from: me,
            to,
            kind,
            re: re.map_or("", |m| m.id.as_str()),
            task: a.value("--task").unwrap_or(task),
            refs: a.value("--refs").unwrap_or(""),
            body: &body,
        },
        &boxes.iter().map(String::as_str).collect::<Vec<_>>(),
    )?;
    out!("{id}");
    if !a.flag("--no-wake") {
        for to in &boxes {
            // One that listens may have taken it before we look.
            if !ctx.store.is_unread(to, &id) {
                eprintln!("{to} has read it");
                continue;
            }
            match wake::wake(&ctx.store, to, None, util::env_u64("OWL_WAKE_GAP", 120)) {
                Ok(how) => eprintln!("{how}"),
                Err(e) => eprintln!("owl: saved {id}, but {to} was not woken: {e}"),
            }
        }
    }
    Ok(0)
}

/// How long a wait blocks: `--timeout`, else `$OWL_WAIT`, else what the
/// agent chose at `init --wait`, else 100 s. An agent's shell call has a
/// time limit of its own, so a bare wait must come back before it; 0 asks
/// for no limit.
fn wait_limit(ctx: &Ctx, flag: Option<&str>) -> Result<Option<u64>> {
    let limit = match flag {
        Some(t) => t
            .parse()
            .map_err(|_| Error::Syntax(format!("bad --timeout: {t}")))?,
        None => {
            let own = ctx
                .me
                .as_ref()
                .and_then(|(me, _)| ctx.store.get(me, "wait").parse().ok());
            util::env_u64("OWL_WAIT", own.unwrap_or(100))
        }
    };
    Ok(Some(limit).filter(|l| *l > 0))
}

/// Print my unread messages, oldest first, then mark them read. A message
/// moves to `cur/` only after it was printed, so a crash in between means
/// a re-read, never a lost message.
fn inbox(ctx: &Ctx, a: &Args) -> Result<u8> {
    a.at_most(0)?;
    let me = ctx.my_inbox()?;
    // -w: with nothing unread, wait for mail first.
    if (a.flag("-w") || a.flag("--wait")) && ctx.store.unread(me).is_empty() {
        let code = watch(ctx, Watch::Quietly, wait_limit(ctx, None)?)?;
        if code != 0 {
            return Ok(code);
        }
    }
    for m in ctx.store.unread(me) {
        // The short id comes first: it is what `owl reply` takes.
        out!("==> {} {} from {}", m.short(), m.kind, m.from);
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
/// What a watch does when mail has come.
#[derive(PartialEq)]
enum Watch {
    /// Report it and go on (`owl watch`).
    Forever,
    /// Report it and return (`owl wait`).
    Once,
    /// Return without a word: the caller prints the mail (`owl inbox -w`).
    Quietly,
}

fn watch(ctx: &Ctx, mode: Watch, timeout: Option<u64>) -> Result<u8> {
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
            if mode != Watch::Quietly {
                out!("inbox {me}: {} new ({})", new.len(), new.join(", "));
            }
            if mode != Watch::Forever {
                fs::write(&beat, "off\n")?; // no longer listening
                return Ok(0);
            }
        }
        if let Some(limit) = timeout
            && util::now() - start >= limit
        {
            out!("inbox {me}: nothing new after {limit} s");
            fs::write(&beat, "off\n")?;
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
        None => out!(
            "agent   none: run `owl init` in this directory, or say an agent's name first: `owl <name> ...`"
        ),
        Some((me, from)) if !store.registered(me) => {
            out!(
                "agent   {me} (from {from}) is not registered under this root: run `owl init {me}`"
            );
        }
        Some((me, from)) => {
            let get = |key: &str| store.get(me, key);
            out!("agent   {me} (from {from}): {}", get("kind"));
            let unread = store.unread(me).len();
            out!(
                "unread  {unread}{}",
                if unread > 0 {
                    "  (read with `owl inbox`)"
                } else {
                    ""
                }
            );
            // Listening is how mail reaches an agent; what its record names
            // is only the fallback for when it does not.
            let beat = store.last_beat(me);
            if store.listening(me) {
                out!("listen  yes: a watch or wait of {me} is running");
            } else {
                let last = if beat == 0 {
                    "never".to_string()
                } else {
                    util::iso(beat)
                };
                let then = match get("wake").as_str() {
                    "codex-queue" if get("thread").is_empty() => format!(
                        "and no Codex thread is recorded: run `owl init {me} --kind codex` inside the session"
                    ),
                    "codex-queue" => "senders fall back to `codex queue`".to_string(),
                    "tmux" if !wake::is_epoch(&get("epoch")) => {
                        "and the handshake of `owl lane start` has not finished".to_string()
                    }
                    "tmux" => "senders fall back to a wake-up typed into its pane".to_string(),
                    _ => "mail waits until `owl watch` (under Monitor) or `owl inbox -w` runs"
                        .to_string(),
                };
                out!("listen  no: nothing listens for {me} (last: {last}); {then}");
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
    let found = copies(store, id)?;
    // A broadcast has one line for each mailbox it went to.
    for m in &found {
        let state = m
            .read_at()
            .map_or("unread".to_string(), |at| format!("read {}", util::iso(at)));
        out!("{} {} -> {} {}: {state}", m.id, m.from, m.to, m.kind);
    }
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
            // A copy of a broadcast names the address it was sent to.
            let of = if m.addr == m.to {
                String::new()
            } else {
                format!(" (of {})", m.addr)
            };
            out!(
                "{at} {} -> {}{of} {} {}{task} {first}",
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

/// Who is here. A stopped or failed lane is gone, and so is an agent that
/// listens for its own mail but has not for an hour and has none unread;
/// `all` lists them too.
fn list(store: &Store, all: bool) -> Result<u8> {
    let mut left = 0;
    for name in store.agents() {
        if gone(store, &name) && !all {
            left += 1;
            continue;
        }
        let r = store.record(&name);
        let get = |key: &str| {
            Some(store::kv(&r, key))
                .filter(|v| !v.is_empty())
                .unwrap_or("-")
        };
        let seen = match unseen(store, &name) {
            None => String::new(),
            Some(None) => " seen=never".to_string(),
            Some(Some(age)) => format!(" seen={}", util::age(age)),
        };
        out!(
            "{name}  {} state={} lead={} task={} unread={}{seen}",
            get("kind"),
            get("state"),
            get("lead"),
            get("task"),
            store.unread(&name).len(),
        );
    }
    if left > 0 {
        eprintln!("({left} gone, not shown: owl ls -a)");
    }
    Ok(0)
}

/// Forget an agent: its record and its mailbox. A lane that still runs
/// is stopped first, by its lead.
fn remove(store: &Store, name: &str) -> Result<()> {
    store::check_name("agent", name)?;
    if !store.registered(name) && !store.has_inbox(name) {
        return Err(Error::Usage(format!("unknown agent: {name}")));
    }
    // Only a lane has a state; one started without tmux is owned by a human.
    if !matches!(store.get(name, "state").as_str(), "" | "stopped" | "failed") {
        return Err(Error::Usage(format!(
            "{name} is a lane that still runs: `owl lane stop {name}` first"
        )));
    }
    Ok(store.remove(name)?)
}

fn agent(store: &Store, a: &Args) -> Result<u8> {
    let verb = a.pos(0, "an agent command: ls, add, set, get, rm or thread")?;
    if verb == "ls" {
        a.at_most(1)?;
        return list(store, a.flag("-a"));
    }
    if verb == "thread" {
        a.at_most(3)?;
        let cwd = a.pos(1, "<cwd>")?;
        let cwd =
            fs::canonicalize(cwd).map_err(|_| Error::Usage(format!("no such directory: {cwd}")))?;
        let since = match a.pos.get(2) {
            Some(s) => s
                .parse()
                .map_err(|_| Error::Syntax(format!("bad <since>: {s}")))?,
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
        "add" => {
            check_free(name)?;
            store.put(name, &pairs()?)?;
        }
        "set" => {
            if !store.registered(name) {
                return Err(unknown());
            }
            if a.pos.len() < 3 {
                return Err(Error::Syntax("set needs key=value".into()));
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
        "rm" => {
            a.at_most(2)?;
            remove(store, name)?;
        }
        other => return Err(Error::Syntax(format!("unknown agent command: {other}"))),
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
            // Without a name the lane is called <repo>-<worktree>-<task>.
            let named = a.pos.len() == 5;
            let first = if named { 2 } else { 1 };
            let (worktree, task) = (a.pos(first, "<worktree>")?, a.pos(first + 1, "<task>")?);
            let name = if named {
                a.pos[1].clone()
            } else {
                lane::default_name(Path::new(worktree), task)
            };
            if !named && store::check_name("agent", &name).is_err() {
                return Err(Error::Usage(format!(
                    "no name can be made from {worktree}: give one before the worktree"
                )));
            }
            check_free(&name)?;
            let started = lane::start(
                &ctx.store,
                &lane::Start {
                    name: &name,
                    worktree,
                    task,
                    brief: a.pos(first + 2, "<brief>")?,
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
        other => return Err(Error::Syntax(format!("unknown lane command: {other}"))),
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
        (verb, _) => return Err(Error::Syntax(format!("bad codex command: {verb}"))),
    }
    Ok(0)
}
