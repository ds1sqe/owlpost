//! What every command shares: the arguments, where the mail is, who is
//! calling, and how agents are named.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::{env, fs};

use crate::error::{Error, Result};
use crate::store::{self, Store};
use crate::{help, util};

/// Options every command takes, before or after the command.
pub const GLOBAL: [&str; 2] = ["--as", "--root"];

pub struct Args {
    pub pos: Vec<String>,
    values: HashMap<String, String>,
    flags: HashSet<String>,
}

impl Args {
    /// `values` take the next argument; `flags` stand alone. Anything else
    /// starting with `-` is refused, so a typo never becomes a message body.
    pub fn parse(argv: &[String], values: &[&str], flags: &[&str]) -> Result<Args> {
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

    pub fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.flags.contains(key)
    }

    pub fn pos(&self, i: usize, what: &str) -> Result<&str> {
        self.pos
            .get(i)
            .map(String::as_str)
            .ok_or_else(|| Error::Syntax(format!("missing {what}")))
    }

    pub fn at_most(&self, n: usize) -> Result<()> {
        match self.pos.get(n) {
            Some(extra) => Err(Error::Syntax(format!("unexpected argument: {extra}"))),
            None => Ok(()),
        }
    }
}

/// Where the state is and who is calling.
pub struct Ctx {
    pub store: Store,
    /// The nearest `.owl/config` above the current directory.
    pub config: Vec<(String, String)>,
    /// The calling agent and where its name came from.
    pub me: Option<(String, &'static str)>,
}

/// Where mail and state are: `--root`, else `$OWL_ROOT`, else `root:` in
/// the config; one folder then, the XDG directories otherwise.
pub fn open_store(flag: Option<&str>, config: &[(String, String)]) -> Store {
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

pub fn nearest_config() -> Vec<(String, String)> {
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

/// The tmux pane this process runs in and its server (`socket,pid`), from
/// the environment tmux sets. Nothing is asked of tmux.
pub fn pane_here() -> Option<(String, String)> {
    let (tmux, pane) = (env::var("TMUX").ok()?, env::var("TMUX_PANE").ok()?);
    let mut parts = tmux.splitn(3, ',');
    let server = format!("{},{}", parts.next()?, parts.next()?);
    (!pane.is_empty()).then_some((server, pane))
}

/// The agent that ran `init` in this very tmux pane, from this directory
/// or one above. It lets several sessions share a directory: the pane
/// tells them apart where one `.owl/config` cannot.
fn by_pane(store: &Store) -> Option<String> {
    let (server, pane) = pane_here()?;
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
    pub fn new(a: &Args) -> Ctx {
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

    pub fn me(&self) -> Result<&str> {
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
    pub fn my_inbox(&self) -> Result<&str> {
        let me = self.me()?;
        if me == crate::POSTMASTER {
            self.store.report_box(me)?;
        }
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

/// A word `owl` reads as a command.
pub fn is_command(word: &str) -> bool {
    help::command(word).is_some()
        || matches!(
            word,
            "help" | "version" | crate::ADDON | crate::VIEW | crate::REMOTE | crate::SERVE
        )
}

/// An agent may not be called like a command, or `owl <agent> <command>`
/// could not be read. `owl` signs owl's own notices, `all` is everyone,
/// and the report box belongs to nobody.
pub fn check_free(name: &str) -> Result<()> {
    if is_command(name) || matches!(name, "owl" | "all" | crate::POSTMASTER) {
        return Err(Error::Usage(format!(
            "{name} is an owl word and cannot be an agent's name"
        )));
    }
    store::check_name("agent", name)
}

fn base(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The name of the repository the checkout `wt` belongs to: its remote's;
/// without one, its main checkout's, or that of the folder above it when
/// the checkout is only called master, main or trunk.
pub fn repo_of(wt: &Path) -> String {
    let remote = util::out(
        "git",
        &["-C", &wt.to_string_lossy(), "remote", "get-url", "origin"],
    )
    .map(|url| {
        let url = url.trim_end_matches('/').trim_end_matches(".git");
        url.rsplit(['/', ':'])
            .next()
            .unwrap_or_default()
            .to_string()
    })
    .filter(|name| !name.is_empty());
    remote.unwrap_or_else(|| {
        let root = repo_root(wt);
        match base(&root).as_str() {
            "master" | "main" | "trunk" => root.parent().map(base).unwrap_or_default(),
            name => name.to_string(),
        }
    })
}

/// The name of the repository a folder is in; `None` when it is in none,
/// or is gone.
#[cfg(any(feature = "view", feature = "remote"))]
pub fn repository(folder: &str) -> Option<String> {
    let folder = Some(folder).filter(|f| !f.is_empty() && Path::new(f).is_dir())?;
    let top = util::out("git", &["-C", folder, "rev-parse", "--show-toplevel"])?;
    Some(repo_of(Path::new(&top))).filter(|repo| !repo.is_empty())
}

/// The name an agent gets when none is given: `<repo>-<worktree>-<task>`,
/// so `tmux ls` and `owl ls` say what each worker is on. With no task it
/// is the name of a session, `<repo>-<worktree>`.
pub fn default_name(worktree: &Path, task: &str) -> String {
    let wt = fs::canonicalize(worktree).unwrap_or_else(|_| worktree.to_path_buf());
    // Named after the worktree, also from a folder inside it.
    let wt = util::out(
        "git",
        &["-C", &wt.to_string_lossy(), "rev-parse", "--show-toplevel"],
    )
    .map_or(wt, PathBuf::from);
    let repo = repo_of(&wt);
    let mut name = String::new();
    // A checkout that is called like its repository is not named twice.
    let folder = Some(base(&wt)).filter(|f| *f != repo).unwrap_or_default();
    for c in format!("{repo}-{folder}-{task}").to_lowercase().chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() {
            c
        } else {
            '-'
        };
        if c != '-' || !(name.is_empty() || name.ends_with('-')) {
            name.push(c);
        }
    }
    name.trim_end_matches('-').to_string()
}

/// Keep `path` (relative to `dir`, a folder with a trailing `/`) out of
/// git through the repository's own `info/exclude`, unless it already is.
pub fn git_exclude(dir: &Path, path: &str) {
    let d = dir.to_string_lossy();
    let probe = if path.ends_with('/') {
        format!("{path}config")
    } else {
        path.to_string()
    };
    if util::out("git", &["-C", &d, "rev-parse", "--is-inside-work-tree"]).as_deref()
        != Some("true")
        || util::ok("git", &["-C", &d, "check-ignore", "-q", &probe])
    {
        return;
    }
    let Some(exclude) = util::out(
        "git",
        &["-C", &d, "rev-parse", "--git-path", "info/exclude"],
    ) else {
        return;
    };
    let exclude = dir.join(exclude);
    if let Some(parent) = exclude.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let old = fs::read_to_string(&exclude).unwrap_or_default();
    let gap = if old.is_empty() || old.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    if fs::write(&exclude, format!("{old}{gap}{path}\n")).is_ok() {
        eprintln!("owl: added {path} to {}", exclude.display());
    }
}

/// The main checkout of the repository `wt` belongs to: the folder that
/// stands for the repository, which a linked worktree is not.
pub fn repo_root(wt: &Path) -> PathBuf {
    util::out(
        "git",
        &[
            "-C",
            &wt.to_string_lossy(),
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ],
    )
    .map(PathBuf::from)
    .and_then(|git| {
        if git.ends_with(".git") {
            git.parent().map(Path::to_path_buf)
        } else {
            Some(git)
        }
    })
    .unwrap_or_else(|| wt.to_path_buf())
}
