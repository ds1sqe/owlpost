//! owl: a post office for AI agents on one machine. Every agent has a
//! mailbox; this program is the mail. Workers in lanes (`owl lane ...`)
//! are an add-on behind the `lane` feature.

mod cli;
mod error;
mod help;
mod store;
mod util;

/// The mailbox for reports about owl itself, as every mail system has one.
/// Nobody registers it: it is made when first written to or read, no
/// broadcast reaches it, and it is never taken for gone.
const POSTMASTER: &str = "postmaster";

/// The add-on: workers in lanes. Its module knows the mail; the mail
/// knows only this word, and hands `owl lane ...` over.
const ADDON: &str = "lane";
#[cfg(feature = "lane")]
mod lane;
#[cfg(not(feature = "lane"))]
mod lane {
    pub const ABOUT: &str = "";
    pub fn run(_: &[String]) -> u8 {
        eprintln!(
            "owl: this owl was built without lanes; `cargo install owlpost` builds it with them"
        );
        1
    }
}

/// The viewer, for a human: the mail as chat rooms. Its module knows the
/// mail; the mail knows only this word, and hands `owl view` over.
const VIEW: &str = "view";
#[cfg(feature = "view")]
mod view;
#[cfg(not(feature = "view"))]
mod view {
    pub const ABOUT: &str = "";
    pub fn run(_: &[String]) -> u8 {
        eprintln!(
            "owl: this owl was built without the viewer; `cargo install owlpost` builds it with it"
        );
        1
    }
}

/// Remotes: the mail of other machines. Their module knows the mail; the
/// mail knows only these words: `owl remote`, and `owl serve`, which the
/// `owl` of another machine starts through ssh.
const REMOTE: &str = "remote";
const SERVE: &str = "serve";
#[cfg(feature = "remote")]
mod remote;
#[cfg(not(feature = "remote"))]
mod remote {
    #[cfg(feature = "view")]
    use crate::{error, store::Store};

    pub const ABOUT: &str = "";
    const WITHOUT: &str =
        "this owl was built without remotes; `cargo install owlpost` builds it with them";
    pub fn run(_: &[String]) -> u8 {
        eprintln!("owl: {WITHOUT}");
        1
    }
    #[cfg(feature = "view")]
    pub fn copies(_: &Store, one: Option<&str>) -> error::Result<Vec<(String, Store)>> {
        one.map_or(Ok(Vec::new()), |_| {
            Err(error::Error::Failed(WITHOUT.into()))
        })
    }
    #[cfg(feature = "view")]
    pub use copies as follow;
    #[cfg(feature = "view")]
    pub fn stop() {}
    #[cfg(feature = "view")]
    pub fn away(_: &Store) -> Option<u64> {
        None
    }
}

use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Read};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;
use std::{env, fs, io, thread};

use cli::{
    Args, Ctx, GLOBAL, check_free, default_name, git_exclude, is_command, nearest_config,
    open_store, pane_here,
};
use error::{Error, Result};
use store::{Kind, Message, Outgoing, Store};

const PROTOCOL: &str = include_str!("../skills/owlpost/references/protocol.md");

fn main() -> ExitCode {
    let argv = env::args_os().skip(1);
    match run(argv.map(|a| a.to_string_lossy().into_owned()).collect()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("owl: {e}");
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
            || !(name == POSTMASTER || store.registered(name) || store.has_inbox(name))
        {
            return Err(match help::nearest(name, &[ADDON, VIEW, REMOTE]) {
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
        eprintln!("{}", overview());
        return Ok(2);
    }
    let cmd = argv.remove(0);
    // The add-on takes its command whole and answers for itself.
    if cmd == ADDON {
        argv.extend(global);
        return Ok(lane::run(&argv));
    }
    if cmd == VIEW {
        argv.extend(global);
        return Ok(view::run(&argv));
    }
    if cmd == REMOTE || cmd == SERVE {
        if cmd == SERVE {
            argv.insert(0, cmd);
        }
        argv.extend(global);
        return Ok(remote::run(&argv));
    }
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

/// The front page. What it says about the add-on is the add-on's own text.
fn overview() -> String {
    help::OVERVIEW.replace(
        "{addon}",
        &[view::ABOUT, remote::ABOUT, lane::ABOUT].concat(),
    )
}

fn show_help(topic: Option<&str>) -> Result<u8> {
    match topic {
        None => out!("{}", overview()),
        Some("protocol") => out!("{}", PROTOCOL.trim_end()),
        Some(ADDON) => return Ok(lane::run(&["help".to_string()])),
        Some(VIEW) => return Ok(view::run(&["--help".to_string()])),
        Some(REMOTE | SERVE) => return Ok(remote::run(&["help".to_string()])),
        Some("files") => out!("{}", help::FILES),
        Some("env") => out!("{}", help::ENV),
        Some("names") => out!("{}", help::NAMES),
        Some("report") => out!("{}", help::REPORT),
        Some(name) => match help::command(name) {
            Some(c) => out!("{}", help::page(c)),
            None => return Err(unknown("help topic", name)),
        },
    }
    Ok(0)
}

/// The guides `owl help <topic>` prints, besides the command pages.
const TOPICS: [&str; 8] = [
    "protocol", "files", "env", "names", "report", "lane", "view", "remote",
];

fn unknown(what: &str, name: &str) -> Error {
    // The add-ons' words are commands as well, though their pages are
    // their own.
    let topics: &[&str] = if what == "command" {
        &[ADDON, VIEW, REMOTE]
    } else {
        &TOPICS
    };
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
            let a = parse(&["--wait", "--lead"], &["--no-bind"])?;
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
            let a = parse(&[], &["--peek", "--full", "-w", "--wait"])?;
            inbox(&Ctx::new(&a), &a)
        }
        "ls" => {
            let a = parse(&[], &["-a"])?;
            a.at_most(1)?;
            list(&Ctx::new(&a).store, a.pos.first(), a.flag("-a"))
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
        "open" => {
            let a = parse(&[], &[])?;
            a.at_most(1)?;
            open(&Ctx::new(&a), a.pos.first())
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
        other => Err(unknown("command", other)),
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
    let here = if no_bind { None } else { pane_here() };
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
            derived = default_name(&cwd, "");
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
             then pass --as {name} (or OWL_AGENT={name}) on each call; if it is no subagent of {bound}, \
             `owl agent set {name} lead=` afterwards. A separate session in its own tmux pane needs none \
             of this"
        )));
    }
    let known = store.registered(name);
    // A record somebody else keeps (an add-on's worker) is not re-made here.
    let owner = store.get(name, "owner");
    if known && !matches!(owner.as_str(), "" | "human") {
        return Err(Error::Usage(format!(
            "{name} is run by {owner}; its record is not yours to change"
        )));
    }

    let mut set: Vec<(&str, String)> = Vec::new();
    if !known {
        set.push(("owner", "human".to_string()));
    }
    // Where this session runs is a fact, not a choice: its directory and
    // its tmux pane (none outside tmux) are looked up every time.
    set.push(("cwd", cwd.to_string_lossy().into_owned()));
    set.push(("state", String::new()));
    // A wake-up was set up for the session before this one, and would
    // reach into it; whoever provides one sets it up again.
    set.push(("notify", String::new()));
    let (server, pane) = here.clone().unwrap_or_default();
    for other in store.agents() {
        // This pane hosts one agent: whoever registered from it before is gone.
        let r = store.record(&other);
        let get = |key: &str| store::kv(&r, key);
        if other != name
            && !pane.is_empty()
            && get("pane") == pane
            && get("tmux") == server
            && matches!(get("owner"), "" | "human")
        {
            store.put(&other, &[("pane", ""), ("tmux", "")])?;
        }
    }
    set.push(("pane", pane));
    set.push(("tmux", server));
    if let Some(wait) = a.value("--wait") {
        wait.parse::<u64>()
            .map_err(|_| Error::Syntax(format!("bad --wait: {wait}")))?;
        set.push(("wait", wait.to_string()));
    }
    // Its lead is the agent that is told when this one leaves mail unread.
    // A subagent's is the session it shares a pane and a directory with:
    // whoever this call would be without the name, looked up on every
    // init as its directory is. An empty `lead` line says it has none.
    let none = store
        .record(name)
        .iter()
        .any(|(key, value)| key == "lead" && value.is_empty());
    let lead = match a.value("--lead") {
        Some(lead) if !store.registered(lead) => {
            return Err(Error::Usage(format!("unknown agent: {lead}")));
        }
        Some(lead) => Some(lead),
        None if no_bind && !none => ctx
            .me()
            .ok()
            .filter(|me| store.registered(me) && !gone_for_good(store, me)),
        None => None,
    };
    if let Some(lead) = lead.filter(|lead| *lead != name) {
        set.push(("lead", lead.to_string()));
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
        git_exclude(&cwd, ".owl/");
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

/// Save a message, then see that the recipient hears of it. The message
/// is what counts: once it is saved the exit code is 0, and a wake-up
/// that did not get through is a line on stderr.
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
/// to, its record names a wake-up hook. `Some(None)`: it should, and never
/// did.
fn unseen(store: &Store, name: &str) -> Option<Option<u64>> {
    match store.last_beat(name) {
        0 => store.get(name, "notify").is_empty().then_some(None),
        beat => Some(Some(util::now().saturating_sub(beat))),
    }
}

fn gone_for_good(store: &Store, name: &str) -> bool {
    matches!(store.get(name, "state").as_str(), "stopped" | "failed")
}

/// Gone: an agent whose record says stopped or failed, and one that only
/// its own listening reaches, when it has not listened for an hour.
/// Nothing of a gone agent is deleted.
fn gone(store: &Store, name: &str) -> bool {
    if name == POSTMASTER {
        return false;
    }
    gone_for_good(store, name)
        || (store.get(name, "notify").is_empty()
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

/// `all`, or a pattern such as `reovim-*`: an address that is nobody's name.
fn is_broadcast(to: &str) -> bool {
    to == "all" || to.contains('*')
}

/// Whether an address names an agent. No broadcast is for the postmaster.
fn names(to: &str, name: &str) -> bool {
    if is_broadcast(to) {
        name != POSTMASTER && (to == "all" || glob(to, name))
    } else {
        to == name
    }
}

fn nobody(to: &str) -> Error {
    Error::Usage(format!("nobody here matches {to} (see: owl ls)"))
}

/// The mailboxes an address names: one agent's, or for a broadcast those
/// of everyone here but me.
fn recipients(store: &Store, to: &str, me: &str) -> Result<Vec<String>> {
    if !is_broadcast(to) {
        if to == POSTMASTER {
            store.report_box(POSTMASTER)?;
        }
        return Ok(vec![to.to_string()]);
    }
    let here: Vec<String> = store
        .agents()
        .into_iter()
        .filter(|name| name != me && names(to, name) && !gone(store, name))
        .collect();
    if here.is_empty() {
        return Err(nobody(to));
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
    // An agent bound to a task writes under it, and an answer under the task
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
    // An ack says "will do": it is read in passing. The one to a `stop` is
    // waited for, before the worktree goes.
    let quiet = match kind {
        _ if a.flag("--no-wake") => true,
        Kind::HelloAck => true,
        Kind::Ack => re.is_none_or(|m| m.kind != "stop"),
        _ => false,
    };
    let id = ctx.store.cast(
        &Outgoing {
            from: me,
            to,
            kind,
            re: re.map_or("", |m| m.id.as_str()),
            task: a.value("--task").unwrap_or(task),
            refs: a.value("--refs").unwrap_or(""),
            quiet,
            body: &body,
        },
        &boxes.iter().map(String::as_str).collect::<Vec<_>>(),
    )?;
    out!("{id}");
    if !quiet {
        for to in &boxes {
            // One that listens may have taken it before we look.
            if !ctx.store.is_unread(to, &id) {
                eprintln!("{to} has read it");
                continue;
            }
            if ctx.store.listening(to) {
                eprintln!("{to} is listening");
                continue;
            }
            if to == POSTMASTER {
                eprintln!("kept for the maintainer, who reads it with `owl postmaster inbox`");
                continue;
            }
            notify(&ctx.store, to, &id);
        }
    }
    Ok(0)
}

/// Tell a recipient that is not listening. Its record may hold a `notify`
/// line with the name of the add-on that wakes it; that add-on is handed
/// `wake <name>`. With none, the mail waits in the mailbox, and the
/// sender is told so.
fn notify(store: &Store, to: &str, id: &str) {
    // A record may name the add-on that wakes its agent. Only that word is
    // taken from it: nothing a record says is run as a command.
    if store.get(to, "notify") != ADDON {
        let last = match store.last_beat(to) {
            0 => "never".to_string(),
            beat => util::iso(beat),
        };
        eprintln!(
            "owl: saved {id}, but {to} was not woken: nothing listens for it (last: {last}). Do not \
             resend: `owl status {id}` says when it is read. {to} listens again with `owl watch` or \
             `owl inbox -w`."
        );
        return;
    }
    let mut argv = vec!["wake".to_string(), to.to_string()];
    if let Some(root) = &store.root {
        argv.extend(["--root".to_string(), root.to_string_lossy().into_owned()]);
    }
    if lane::run(&argv) != 0 {
        eprintln!(
            "owl: saved {id}, but {to} was not woken. Do not resend: `owl status {id}` says when \
             it is read."
        );
    }
}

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
    // -w: with nothing unread that is worth waking for, wait for mail first.
    if (a.flag("-w") || a.flag("--wait")) && ctx.store.loud(me).is_empty() {
        let code = watch(ctx, Watch::Quietly, wait_limit(ctx, None)?)?;
        if code != 0 {
            return Ok(code);
        }
    }
    for m in ctx.store.unread(me) {
        // The file is whole mail; a reader wants the letter. --full shows
        // the file itself, with every header.
        if a.flag("--full") {
            let head = format!("==> {} {} from {}", m.short(), m.kind, m.from);
            out!("{head}\n{}\n", whole(&m.raw));
        } else {
            out!("{}", show(&ctx.store, &m));
        }
        if !a.flag("--peek") {
            ctx.store.mark_read(&m)?;
        }
    }
    Ok(0)
}

/// A message's file as `--full` prints it, below its `==>` line. A line of
/// the file that reads like the start of one gets a `>` before it, as
/// mbox does with `From `. Only the ASCII signs of a line are looked at:
/// blanks and signs that are not drawn may stand before `==>` or in it.
/// Where they start with `==>`, after any `>`, the line is quoted, so a
/// line that reads `==> ...` with no `>` before it is owl's own.
// ponytail: signs that only look like `==>` (full-width ones) pass, and a
// line in another writing whose first ASCII signs are `==>` is quoted for
// nothing. A table of what is not drawn, and of look-alikes, when either
// matters.
fn whole(raw: &str) -> String {
    let quote = |line: &str| {
        let seen = line.chars().filter(char::is_ascii_graphic);
        let mark = seen.skip_while(|c| *c == '>').take(3).eq("==>".chars());
        format!("{}{line}", if mark { ">" } else { "" })
    };
    let lines: Vec<String> = raw.trim_end_matches('\n').split('\n').map(quote).collect();
    lines.join("\n")
}

/// A message as it is shown: one line in the shape of a commit's first
/// line, `kind(task): first line of the text`, after brackets that say
/// who sent it, how long ago, its short id (what `owl reply` takes) and,
/// for a broadcast, the address. Then only what applies: for a reply, who
/// wrote what it answers and that message's first line; pointers; the
/// rest of the text, quoted. A one-line message is one line.
fn show(store: &Store, m: &Message) -> String {
    let cast = if m.addr == m.to {
        String::new()
    } else {
        format!("[ to {} ]", m.addr)
    };
    let mut text = headline(m, &m.from, &cast);
    let lines = m.body().lines().skip_while(|l| l.trim().is_empty());
    let lines = lines.skip(1);
    if !m.re.is_empty() {
        text += &match store.find(&m.re).first() {
            Some(asked) => {
                let first = asked
                    .body()
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .trim();
                let cut: String = first.chars().take(72).collect();
                let more = if cut.len() < first.len() { "..." } else { "" };
                format!("\nre {}: {cut}{more}", asked.from)
            }
            // The answered message is gone; its id is what is left.
            None => format!("\nre {}", m.re.get(..8).unwrap_or(&m.re)),
        };
    }
    let refs = m.header("X-Owl-Refs");
    if !refs.is_empty() {
        text += &format!("\nrefs {refs}");
    }
    // The blank line after the first one only parts the point from the
    // details; it is not shown.
    for line in lines.skip_while(|l| l.trim().is_empty()) {
        text += format!("\n> {line}").trim_end();
    }
    text
}

/// The first line of a message as it is shown, `who` in its first bracket.
fn headline(m: &Message, who: &str, more: &str) -> String {
    let age = util::age(util::now().saturating_sub(util::mtime_secs(&m.path)));
    let scope = if m.task.is_empty() {
        String::new()
    } else {
        format!("({})", m.task)
    };
    let mut lines = m.body().lines().map(str::trim);
    let first = lines.find(|l| !l.is_empty()).unwrap_or("");
    format!(
        "[ {who} ][ {age} ago ][ {} ]{more} {}{scope}: {first}",
        m.short(),
        m.kind
    )
}

/// Every message that still waits for a reply of whom it was sent to,
/// oldest first. The mail itself says so: a reply names what it answers.
/// A newer `done` of a task takes the place of the older one, and what an
/// agent had open ends with it, when its lane is stopped or it is
/// forgotten: `since`, a message stamp in its record, is where it starts.
// ponytail: reads every message of the store, as `log` does. An index by
// id when that is felt.
fn waiting(store: &Store) -> Vec<Message> {
    let ended: HashMap<String, String> = store
        .agents()
        .into_iter()
        .map(|name| {
            let at = store.get(&name, "since");
            // Stopped by an owl that wrote no time: all it had is over.
            let at = if at.is_empty() && gone_for_good(store, &name) {
                "~".to_string()
            } else {
                at
            };
            (name, at)
        })
        .collect();
    let paths = store.all_paths();
    let mail: Vec<Message> = paths.iter().filter_map(|path| store.read(path)).collect();
    let talk = |m: &Message| (m.from.clone(), m.to.clone(), m.task.clone());
    let (mut replied, mut done) = (HashSet::new(), HashMap::new());
    for m in &mail {
        replied.insert((m.re.clone(), m.from.clone()));
        if m.kind == "done" && !m.task.is_empty() {
            done.insert(talk(m), m.id.clone());
        }
    }
    let lives = |name: &str, m: &Message| ended.get(name).is_some_and(|at| *at < m.name);
    let waits = |m: &Message| {
        let asks = matches!(
            m.kind.as_str(),
            "question" | "done" | "blocked" | "answer" | "fix" | "rebase" | "stop"
        );
        asks && m.addr == m.to
            && !replied.contains(&(m.id.clone(), m.to.clone()))
            && (m.kind != "done" || done.get(&talk(m)).is_none_or(|last| *last == m.id))
            && lives(&m.from, m)
            && lives(&m.to, m)
    };
    mail.into_iter().filter(waits).collect()
}

/// What waits for me and what I wait for; or whoever `who` names.
fn open(ctx: &Ctx, who: Option<&String>) -> Result<u8> {
    let me = match who {
        Some(who) if !ctx.store.agents().iter().any(|name| names(who, name)) => {
            return Err(nobody(who));
        }
        Some(who) => who,
        None => ctx.my_inbox()?,
    };
    let (mine, others): (Vec<Message>, Vec<Message>) = waiting(&ctx.store)
        .into_iter()
        .filter(|m| names(me, &m.to) || names(me, &m.from))
        .partition(|m| names(me, &m.to));
    if mine.is_empty() && others.is_empty() {
        out!("nothing is open for {me}");
    }
    let title = if who.is_some() { me } else { "me" };
    for (title, mail, theirs) in [(title, &mine, true), ("others", &others, false)] {
        if !mail.is_empty() {
            out!("waits for {title}");
        }
        for m in mail {
            // The other side of it; with a pattern either may be anyone.
            let other = match theirs {
                _ if is_broadcast(me) => format!("{} -> {}", m.from, m.to),
                true => m.from.clone(),
                false => m.to.clone(),
            };
            out!("  {}", headline(m, &other, ""));
        }
    }
    Ok(0)
}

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

/// Report new unread mail: one line per batch, each message once. Quiet
/// mail alone is no reason for a line; the next one counts it. Every tick writes the watch heartbeat, which is how others know this agent
/// is listening.
fn watch(ctx: &Ctx, mode: Watch, timeout: Option<u64>) -> Result<u8> {
    let me = ctx.my_inbox()?;
    let beat = ctx.store.heartbeat(me);
    let (tick, start) = (util::env_u64("OWL_TICK", 1), util::now());
    let mut told = HashSet::new();
    loop {
        fs::write(&beat, format!("{}\n", util::now()))?;
        // Unread mail already there at start is reported too, so a
        // re-armed watch catches up.
        let unread = ctx.store.unread(me).into_iter();
        let (quiet, new): (Vec<Message>, Vec<Message>) = unread
            .filter(|m| !told.contains(&m.id))
            .partition(Message::quiet);
        if !new.is_empty() {
            told.extend(new.iter().chain(&quiet).map(|m| m.id.clone()));
            if mode != Watch::Quietly {
                let what = Message::tally(&new, quiet.len());
                out!("inbox {me}: {} new {what}", new.len());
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
            out!("agent   {me} (from {from})");
            let unread = store.unread(me).len();
            out!(
                "unread  {unread}{}",
                if unread > 0 {
                    "  (read with `owl inbox`)"
                } else {
                    ""
                }
            );
            let mut open = waiting(store);
            open.retain(|m| m.from == me || m.to == me);
            if !open.is_empty() {
                out!("open    {}  (see: owl open)", open.len());
            }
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
                let then = if get("notify").is_empty() {
                    "mail waits until `owl watch` (under Monitor) or `owl inbox -w` runs"
                } else {
                    "a sender then has its wake-up hook wake it"
                };
                out!("listen  no: nothing listens for {me} (last: {last}); {then}");
            }
            // Agents that answer to me, whose mail waits on their own
            // listening, and who have stopped listening.
            for other in store.agents() {
                let unread = store.unread(&other).len();
                if store.get(&other, "lead") == me
                    && !store.loud(&other).is_empty()
                    && store.get(&other, "notify").is_empty()
                    && !store.listening(&other)
                    && !gone_for_good(store, &other)
                {
                    let last = match store.last_beat(&other) {
                        0 => "never".to_string(),
                        beat => format!("{} ago", util::age(util::now().saturating_sub(beat))),
                    };
                    out!(
                        "leads   {other}: {unread} unread and not listening (last: {last}); \
                         its mail waits until it runs `owl {other} inbox`"
                    );
                }
            }
        }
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
/// Filters that no message fits are said on stderr: a misspelt name would
/// read like an agent without mail.
fn log(store: &Store, a: &Args) -> Result<u8> {
    let (task, agent) = (a.value("--task"), a.value("--agent"));
    let mut shown = HashSet::new();
    let mut none = task.is_some() || agent.is_some();
    loop {
        for path in store.all_paths() {
            if !shown.insert(path.clone()) {
                continue;
            }
            let Some(m) = store.read(&path) else { continue };
            if task.is_some_and(|t| m.task != t)
                || agent.is_some_and(|a| !names(a, &m.from) && !names(a, &m.to))
            {
                continue;
            }
            none = false;
            if a.flag("--full") {
                out!("==> {}", path.display());
                out!("{}", whole(&m.raw));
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
        if none {
            let said = [("--agent", agent), ("--task", task)]
                .into_iter()
                .filter_map(|(flag, value)| Some(format!(" {flag} {}", value?)));
            eprintln!("(no message fits{})", said.collect::<String>());
            none = false;
        }
        if !a.flag("-f") {
            return Ok(0);
        }
        util::sleep(2);
    }
}

/// Who is here. A stopped or failed agent is gone, and so is one that
/// listens for its own mail but has not for an hour and has none unread;
/// `all` lists them too. With an address, only whom `owl send` would write
/// to: one agent by its name, gone or not, or those a broadcast is for.
fn list(store: &Store, to: Option<&String>, all: bool) -> Result<u8> {
    let (mut left, mut listed) = (0, 0);
    for name in store.agents() {
        if to.is_some_and(|to| !names(to, &name)) {
            continue;
        }
        let asked = to.is_some_and(|to| !is_broadcast(to));
        if gone(store, &name) && !all && !asked {
            left += 1;
            continue;
        }
        listed += 1;
        let r = store.record(&name);
        let get = |key: &str| {
            Some(store::kv(&r, key))
                .filter(|v| !v.is_empty())
                .unwrap_or("-")
        };
        let kind = Some(store::kv(&r, "kind"))
            .filter(|k| !k.is_empty())
            .unwrap_or("agent");
        let seen = match unseen(store, &name) {
            None => String::new(),
            Some(None) => " seen=never".to_string(),
            Some(Some(age)) => format!(" seen={}", util::age(age)),
        };
        out!(
            "{name}  {kind} state={} lead={} task={} unread={}{seen}",
            get("state"),
            get("lead"),
            get("task"),
            store.unread(&name).len(),
        );
    }
    if left > 0 {
        eprintln!("({left} gone, not shown: owl ls -a)");
    }
    match to {
        Some(to) if listed == 0 => Err(nobody(to)),
        _ => Ok(0),
    }
}

/// Forget an agent: its record and its mailbox. One that still runs is
/// stopped first, by whoever started it.
fn remove(store: &Store, name: &str) -> Result<()> {
    store::check_name("agent", name)?;
    if !store.registered(name) && !store.has_inbox(name) {
        return Err(Error::Usage(format!("unknown agent: {name}")));
    }
    // A state is kept by whoever runs the agent; while it runs, it stays.
    let state = store.get(name, "state");
    if !matches!(state.as_str(), "" | "stopped" | "failed") {
        return Err(Error::Usage(format!(
            "{name} still runs (state {state}): stop it first"
        )));
    }
    let reports = store.unread(name).len();
    if name == POSTMASTER && reports > 0 {
        return Err(Error::Usage(format!(
            "{name} holds {reports} unread reports for the maintainer: `owl {name} inbox` first"
        )));
    }
    Ok(store.remove(name)?)
}

fn agent(store: &Store, a: &Args) -> Result<u8> {
    let verb = a.pos(0, "an agent command: ls, add, set, get or rm")?;
    if verb == "ls" {
        a.at_most(2)?;
        return list(store, a.pos.get(1), a.flag("-a"));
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
