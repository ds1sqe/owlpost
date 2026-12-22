//! Lanes: workers on top of the mailboxes. One task, one git worktree, one
//! worker each, started and stopped by its lead. Everything that knows a
//! Codex or Claude CLI lives here, behind the `lane` feature; the mail
//! works without it.

mod codex;
mod error;
mod help;
mod hook;
mod start;
mod sup;
mod tmux;
mod wake;

use std::path::{Path, PathBuf};
use std::{env, fs};

use crate::cli::{Args, Ctx, GLOBAL, check_free, default_name};
use crate::help::page;
use crate::{out, store, util};
use error::{Error, Result};
use help::{LANE_ENV, LANE_OVERVIEW, lane_command};

/// What the mail's front page says about this add-on.
pub const ABOUT: &str = "\
Add-on
  lane ...           workers (Codex or Claude) in git worktrees: owl lane help

";

/// The guides travel with the program, so a lane does not depend on where
/// the repository is checked out.
const LEAD: &str = include_str!("../../skills/owlpost/SKILL.md");
const WORKER: &str = include_str!("../../skills/owlpost-worker/SKILL.md");

/// A skill without its front matter, which is for the CLI that loads it,
/// not for a reader.
fn skill_body(skill: &str) -> &str {
    skill
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---\n"))
        .map_or(skill, |(_, body)| body)
        .trim()
}

/// `owl lane <command> ...`: `argv` starts at the command; the global
/// options, if any, follow it. The lanes report their own errors and
/// return the exit code, so nothing of theirs crosses into the mail.
pub fn run(argv: &[String]) -> u8 {
    // Global options may also come before the command.
    let mut argv = argv.to_vec();
    while argv.len() >= 2 && GLOBAL.contains(&argv[0].as_str()) {
        argv.rotate_left(2);
    }
    match command(&argv) {
        Ok(code) => code,
        Err(e) => {
            if !matches!(e, Error::NoServer) {
                eprintln!("owl lane: {e}");
            }
            e.code()
        }
    }
}

fn command(argv: &[String]) -> Result<u8> {
    let Some(cmd) = argv
        .first()
        .filter(|first| !first.starts_with("--") || *first == "--help")
    else {
        eprintln!("{LANE_OVERVIEW}");
        return Ok(2);
    };
    let argv = &argv[1..];
    if matches!(cmd.as_str(), "help" | "--help" | "-h") {
        match argv
            .first()
            .map(String::as_str)
            .filter(|topic| !topic.starts_with("--"))
        {
            None => out!("{LANE_OVERVIEW}"),
            Some("env") => out!("{LANE_ENV}"),
            Some("lead") => out!("{}", skill_body(LEAD)),
            Some("worker") => out!("{}", skill_body(WORKER)),
            Some(name) => match lane_command(name) {
                Some(c) => out!("{}", page(c)),
                None => {
                    return Err(Error::Syntax(format!(
                        "unknown help topic: {name} (see: owl lane help)"
                    )));
                }
            },
        }
        return Ok(0);
    }
    let known = lane_command(cmd);
    if let Some(c) = known
        && matches!(argv.first().map(String::as_str), Some("--help" | "-h"))
    {
        out!("{}", page(c));
        return Ok(0);
    }
    dispatch(cmd, argv).map_err(|e| match (e, known) {
        (Error::Syntax(m), Some(c)) => Error::Syntax(format!(
            "{m}\nusage: {}\n(more: owl lane help {})",
            c.usage, c.name
        )),
        (e, _) => e,
    })
}

fn dispatch(cmd: &str, argv: &[String]) -> Result<u8> {
    let parse = |values: &[&str], flags: &[&str]| Args::parse(argv, values, flags);
    match cmd {
        "start" => {
            let a = parse(
                &["--lead", "--kind", "--codex-home", "--model"],
                &["--trust", "--no-tmux"],
            )?;
            let ctx = Ctx::new(&a);
            a.at_most(4)?;
            let lead = match a.value("--lead") {
                Some(lead) => lead,
                None => ctx.me()?,
            };
            // Without a name the lane is called <repo>-<worktree>-<task>.
            let named = a.pos.len() == 4;
            let first = usize::from(named);
            let (worktree, task) = (a.pos(first, "<worktree>")?, a.pos(first + 1, "<task>")?);
            let name = if named {
                a.pos[0].clone()
            } else {
                default_name(Path::new(worktree), task)
            };
            if !named && store::check_name("agent", &name).is_err() {
                return Err(Error::Usage(format!(
                    "no name can be made from {worktree}: give one before the worktree"
                )));
            }
            check_free(&name)?;
            let started = start::start(
                &ctx.store,
                &start::Start {
                    name: &name,
                    worktree,
                    task,
                    brief: a.pos(first + 2, "<brief>")?,
                    lead,
                    kind: a.value("--kind").unwrap_or("codex"),
                    trust: a.flag("--trust"),
                    codex_home: a.value("--codex-home"),
                    model: a.value("--model"),
                    no_tmux: a.flag("--no-tmux"),
                },
            )?;
            out!("{started}");
        }
        "ls" => {
            let a = parse(&[], &[])?;
            a.at_most(0)?;
            let ctx = Ctx::new(&a);
            let me = ctx.me()?;
            for lane in ctx.store.agents() {
                let r = ctx.store.record(&lane);
                let get = |key: &str| {
                    Some(store::kv(&r, key))
                        .filter(|v| !v.is_empty())
                        .unwrap_or("-")
                };
                if get("lead") != me || get("state") == "stopped" {
                    continue;
                }
                let unread = ctx.store.unread(&lane).len();
                if get("owner") == "owl" {
                    let model = match get("model") {
                        "-" => String::new(),
                        model => format!(", model {model}"),
                    };
                    out!(
                        "lane    {lane}: {} (health {}), task {}{model}, {unread} unread",
                        get("state"),
                        get("health"),
                        get("task"),
                    );
                } else {
                    // An agent I lead that is no lane: a subagent.
                    let listens = if ctx.store.listening(&lane) {
                        ""
                    } else {
                        "not "
                    };
                    out!("agent   {lane}: {unread} unread, {listens}listening");
                }
            }
            match sup::running(&ctx.store) {
                Some(pid) => out!("super   running (pid {pid})"),
                None => out!("super   not running (a lane start launches it)"),
            }
        }
        // A Codex session that is an agent but no lane: record how to reach
        // it while it does not listen.
        "attach" => {
            let a = parse(&["--codex-home"], &[])?;
            a.at_most(0)?;
            let ctx = Ctx::new(&a);
            let me = ctx.my_inbox()?;
            // A lane's worker is woken the way its lane set up.
            let owner = ctx.store.get(me, "owner");
            if !matches!(owner.as_str(), "" | "human") {
                return Err(Error::Usage(format!(
                    "{me} is run by {owner}; how it is woken is not yours to change"
                )));
            }
            let home = a
                .value("--codex-home")
                .map(String::from)
                .or_else(|| Some(ctx.store.get(me, "codex_home")).filter(|h| !h.is_empty()))
                .or_else(|| env::var("CODEX_HOME").ok())
                .map_or_else(|| util::home().join(".codex"), PathBuf::from);
            let cwd = env::current_dir()?;
            let real = fs::canonicalize(&cwd).unwrap_or(cwd);
            let thread = wake::thread(&home, &real, util::now().saturating_sub(86_400)).ok_or_else(|| {
                Error::Failed(format!(
                    "no Codex thread found for {} in {}: run `owl lane attach` inside the Codex session",
                    real.display(),
                    home.display()
                ))
            })?;
            ctx.store.put(
                me,
                &[
                    ("kind", "codex"),
                    ("wake", "codex-queue"),
                    ("thread", &thread),
                    ("codex_home", &util::realpath_m(&home).to_string_lossy()),
                    ("notify", crate::ADDON),
                ],
            )?;
            out!(
                "attached {me}: Codex thread {thread}; mail that finds it not listening wakes it with `codex queue`"
            );
        }
        "stop" => {
            let a = parse(&[], &[])?;
            a.at_most(1)?;
            let name = a.pos(0, "<name>")?;
            store::check_name("agent", name)?;
            for line in start::stop(&Ctx::new(&a).store, name) {
                out!("{line}");
            }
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
        }
        "wake" => {
            let a = parse(&[], &[])?;
            a.at_most(1)?;
            let gap = util::env_u64("OWL_WAKE_GAP", 120);
            // On stderr: `owl send` calls this, and its stdout is the id.
            eprintln!(
                "{}",
                wake::wake(&Ctx::new(&a).store, a.pos(0, "<agent>")?, None, gap)?
            );
        }
        "codex" => return codex_cmd(&parse(&[], &[])?),
        // What a Codex worker's Stop hook runs (`lane start` writes it).
        "hook" => {
            let a = parse(&[], &[])?;
            a.at_most(0)?;
            let store = Ctx::new(&a).store;
            return hook::run(&store, store.root.as_deref());
        }
        "thread" => {
            let a = parse(&[], &[])?;
            a.at_most(2)?;
            let cwd = a.pos(0, "<cwd>")?;
            let cwd = fs::canonicalize(cwd)
                .map_err(|_| Error::Usage(format!("no such directory: {cwd}")))?;
            let since = match a.pos.get(1) {
                Some(s) => s
                    .parse()
                    .map_err(|_| Error::Syntax(format!("bad <since>: {s}")))?,
                // A live session keeps writing its rollout, so a day is plenty.
                None => util::now().saturating_sub(86_400),
            };
            let home = env::var_os("CODEX_HOME")
                .map_or_else(|| util::home().join(".codex"), PathBuf::from);
            match wake::thread(&home, &cwd, since) {
                Some(id) => out!("{id}"),
                None => return Ok(1),
            }
        }
        other => {
            return Err(Error::Syntax(format!(
                "unknown lane command: {other} (see: owl lane help)"
            )));
        }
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
