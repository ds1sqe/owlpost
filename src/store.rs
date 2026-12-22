//! The post office: agents, their records and their mail, as files.
//! Nothing here knows who the agents are or how they are woken.
//!
//! Mail is real mail. Each agent has a Maildir, and each message is one
//! file with standard headers, so any mail tool can open a mailbox:
//!
//! ```text
//! <mail>/<agent>/tmp/    a message while it is being written
//! <mail>/<agent>/new/    unread: <utc stamp>-<id>
//! <mail>/<agent>/cur/    read:   <utc stamp>-<id>:2,S   (reading moves it)
//!
//! <state>/agents/<agent>/agent   registry record, `key: value` lines
//! <state>/agents/<agent>/wake    the last wake attempt
//! <state>/agents/<agent>/watch   heartbeat of the agent's own watch
//! <state>/log/owl.log            what add-ons report
//! ```
//!
//! `<mail>` and `<state>` follow the XDG directories
//! (`~/.local/share/owlpost`, `~/.local/state/owlpost`), or sit side by
//! side under one root when one is given.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::error::{Error, Result};
use crate::util;

/// The domain of every address: `<agent>@owl`, `<id>@owl`.
const DOMAIN: &str = "owl";
/// What a file in `cur/` ends with: Maildir's "seen" flag.
const SEEN: &str = ":2,S";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Hello,
    HelloAck,
    Question,
    Answer,
    Fix,
    Rebase,
    Stop,
    Ack,
    Done,
    Blocked,
    Note,
}

impl Kind {
    const ALL: [(Kind, &'static str); 11] = [
        (Kind::Hello, "hello"),
        (Kind::HelloAck, "hello-ack"),
        (Kind::Question, "question"),
        (Kind::Answer, "answer"),
        (Kind::Fix, "fix"),
        (Kind::Rebase, "rebase"),
        (Kind::Stop, "stop"),
        (Kind::Ack, "ack"),
        (Kind::Done, "done"),
        (Kind::Blocked, "blocked"),
        (Kind::Note, "note"),
    ];

    pub fn parse(s: &str) -> Result<Kind> {
        Self::ALL
            .iter()
            .find(|(_, name)| *name == s)
            .map(|(kind, _)| *kind)
            .ok_or_else(|| Error::Usage(format!("unknown kind: {s}")))
    }

    pub fn as_str(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(kind, _)| *kind == self)
            .map_or("note", |(_, name)| name)
    }

    /// These answer one message, so they must name it.
    pub fn needs_re(self) -> bool {
        matches!(self, Kind::Answer | Kind::Ack | Kind::HelloAck)
    }
}

/// Agent and task names: `[a-z0-9][a-z0-9-]*`. They become directory,
/// address and tmux session names.
pub fn check_name(what: &str, s: &str) -> Result<()> {
    let ok = s
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(Error::Usage(format!("bad {what} name: {s}")))
    }
}

/// `key: value` lines: the format of agent records and `.owl/config`.
pub fn parse_kv(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            l.split_once(": ")
                .or_else(|| l.strip_suffix(':').map(|k| (k, "")))
        })
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub fn kv<'a>(pairs: &'a [(String, String)], key: &str) -> &'a str {
    pairs.iter().find(|(k, _)| k == key).map_or("", |(_, v)| v)
}

fn set_kv(pairs: &mut Vec<(String, String)>, key: &str, value: &str) {
    pairs.retain(|(k, _)| k != key);
    pairs.push((key.to_string(), value.to_string()));
}

pub fn format_kv(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}: {v}\n")).collect()
}

/// Write through a hidden temporary name and rename, so a reader never
/// sees half a record.
fn write_atomic(path: &Path, data: &str) -> io::Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::other(format!(
            "not a file path: {}",
            path.display()
        )));
    };
    let tmp = dir.join(format!(".{}.tmp", name.to_string_lossy()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

/// A file of such lines; none when it cannot be read.
pub fn read_kv(path: &Path) -> Vec<(String, String)> {
    fs::read_to_string(path)
        .map(|text| parse_kv(&text))
        .unwrap_or_default()
}

/// The directory binding: `<dir>/.owl/config` says which agent works here.
pub fn read_config(dir: &Path) -> Vec<(String, String)> {
    read_kv(&dir.join(".owl/config"))
}

/// Merge `pairs` into `<dir>/.owl/config`.
pub fn write_config(dir: &Path, pairs: &[(&str, &str)]) -> Result<()> {
    let mut config = read_config(dir);
    for (k, v) in pairs {
        set_kv(&mut config, k, v);
    }
    fs::create_dir_all(dir.join(".owl"))?;
    write_atomic(&dir.join(".owl/config"), &format_kv(&config))?;
    Ok(())
}

pub struct Message {
    pub path: PathBuf,
    /// The file name without Maildir flags: `<utc stamp>-<id>`.
    pub name: String,
    pub id: String,
    pub from: String,
    /// The agent whose mailbox it lies in.
    pub to: String,
    /// The To header: that agent, or the address of a broadcast (`all`,
    /// `reovim-*`).
    pub addr: String,
    pub kind: String,
    pub task: String,
    pub re: String,
    /// The whole file, headers included.
    pub raw: String,
}

/// `<stamp>-<id>` or `<stamp>-<id>:2,S` -> (`<stamp>-<id>`, `<id>`)
fn name_and_id(path: &Path) -> Option<(&str, &str)> {
    let name = path.file_name()?.to_str()?.split(':').next()?;
    let id = name.get(name.len().checked_sub(36)?..)?;
    util::is_uuid(id).then_some((name, id))
}

/// `<agent>@owl` -> `<agent>`; `<<id>@owl>` -> `<id>`
fn local(address: &str) -> &str {
    address
        .trim_matches(['<', '>', ' '])
        .split('@')
        .next()
        .unwrap_or("")
}

impl Message {
    fn read(path: PathBuf) -> Option<Message> {
        let (name, id) = name_and_id(&path)?;
        let (name, id) = (name.to_string(), id.to_string());
        let raw = String::from_utf8_lossy(&fs::read(&path).ok()?).into_owned();
        let head = raw
            .split_once("\n\n")
            .map_or(raw.as_str(), |(head, _)| head);
        let header = |key: &str| {
            head.lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map_or("", |(_, v)| v.trim())
        };
        let (from, re) = (local(header("From")), local(header("In-Reply-To")));
        let (from, re) = (from.to_string(), re.to_string());
        let addr = local(header("To")).to_string();
        let to = path.parent()?.parent()?.file_name()?.to_str()?.to_string();
        let (kind, task) = (
            header("X-Owl-Kind").to_string(),
            header("X-Owl-Task").to_string(),
        );
        Some(Message {
            path,
            name,
            id,
            from,
            to,
            addr,
            kind,
            task,
            re,
            raw,
        })
    }

    /// One header's value, empty when the message has none.
    pub fn header(&self, key: &str) -> &str {
        let head = self
            .raw
            .split_once("\n\n")
            .map_or(self.raw.as_str(), |(head, _)| head);
        head.lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map_or("", |(_, v)| v.trim())
    }

    /// It wakes nobody: it is read with the next mail that does.
    pub fn quiet(&self) -> bool {
        !self.header("X-Owl-Quiet").is_empty()
    }

    /// Mail as a wake-up names it: `(w1 question 5f5e57b3), 3 quiet`.
    pub fn tally(loud: &[Message], quiet: usize) -> String {
        let loud: Vec<String> = loud
            .iter()
            .map(|m| format!("{} {} {}", m.from, m.kind, m.short()))
            .collect();
        let quiet = match quiet {
            0 => String::new(),
            n => format!(", {n} quiet"),
        };
        format!("({}){quiet}", loud.join(", "))
    }

    pub fn body(&self) -> &str {
        self.raw.split_once("\n\n").map_or("", |(_, body)| body)
    }

    /// The first eight characters of the id, for event lines.
    pub fn short(&self) -> &str {
        &self.id[..self.id.len().min(8)]
    }

    /// When it was read: the time it moved into `cur/`. `None` while unread.
    pub fn read_at(&self) -> Option<u64> {
        let folder = self.path.parent()?.file_name()?;
        (folder == "cur").then(|| fs::metadata(&self.path).map_or(0, |m| m.ctime().max(0) as u64))
    }
}

pub struct Outgoing<'a> {
    pub from: &'a str,
    /// One agent, or the address of a broadcast (`all`, `reovim-*`).
    pub to: &'a str,
    pub kind: Kind,
    /// Empty when the message answers nothing.
    pub re: &'a str,
    /// Empty for talk outside a task.
    pub task: &'a str,
    /// Comma-separated, e.g. `plan:auth,file:src/x.rs:12`.
    pub refs: &'a str,
    /// Nobody is to be woken for it.
    pub quiet: bool,
    pub body: &'a str,
}

pub struct Store {
    /// The mailboxes.
    pub mail: PathBuf,
    /// Records, heartbeats and the log.
    pub state: PathBuf,
    /// Set when both sit under one folder the caller chose.
    pub root: Option<PathBuf>,
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    // The specification ignores relative values.
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| util::home().join(fallback))
        .join("owlpost")
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| name_and_id(p).is_some())
        .collect();
    paths.sort();
    paths
}

impl Store {
    /// Everything under one folder: `<root>/mail` and `<root>/state`.
    pub fn at(root: &Path) -> Store {
        Store {
            mail: root.join("mail"),
            state: root.join("state"),
            root: Some(root.to_path_buf()),
        }
    }

    /// The conventional places: `$XDG_DATA_HOME/owlpost` for mail,
    /// `$XDG_STATE_HOME/owlpost` for state and logs.
    pub fn xdg() -> Store {
        Store {
            mail: xdg("XDG_DATA_HOME", ".local/share"),
            state: xdg("XDG_STATE_HOME", ".local/state"),
            root: None,
        }
    }

    /// Create a folder of the store. Mail and state are their owner's
    /// alone: the top folder `dir` lies under is made 0700, as the XDG
    /// specification asks of a directory it has to make, so nothing below
    /// needs a mode of its own. One that is already there keeps its mode.
    pub fn make_dir(&self, dir: &Path) -> io::Result<()> {
        for top in [&self.mail, &self.state] {
            if dir.starts_with(top) {
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(top)?;
            }
        }
        fs::create_dir_all(dir)
    }

    /// An agent's Maildir.
    pub fn mailbox(&self, agent: &str) -> PathBuf {
        self.mail.join(agent)
    }

    fn agent_state(&self, agent: &str) -> PathBuf {
        self.state.join("agents").join(agent)
    }

    /// The file an agent's `watch` or `wait` rewrites every tick.
    pub fn heartbeat(&self, agent: &str) -> PathBuf {
        self.agent_state(agent).join("watch")
    }

    /// Seconds since the epoch of the last heartbeat; 0 when there was none.
    pub fn last_beat(&self, agent: &str) -> u64 {
        util::mtime_secs(&self.heartbeat(agent))
    }

    /// The agent's own watch or wait is running: its heartbeat (rewritten
    /// every second) is under 10 s old and was not closed. A wait that
    /// returns closes it, and one that was killed goes stale in 10 s, so
    /// nobody takes the agent for listening long after it has stopped.
    pub fn listening(&self, agent: &str) -> bool {
        util::now().saturating_sub(self.last_beat(agent)) < 10
            && fs::read_to_string(self.heartbeat(agent)).is_ok_and(|beat| beat.trim() != "off")
    }

    /// When the agent last read a message: `cur/` changes with each one.
    #[allow(dead_code)] // for add-ons; the mail itself has no call for it
    pub fn last_read(&self, agent: &str) -> Option<SystemTime> {
        util::mtime(&self.mailbox(agent).join("cur"))
    }

    /// Append one event to `<state>/log/owl.log`.
    #[allow(dead_code)] // for add-ons; the mail itself has no call for it
    pub fn log(&self, event: &str) {
        let dir = self.state.join("log");
        let _ = self.make_dir(&dir);
        if let Ok(mut f) = File::options()
            .create(true)
            .append(true)
            .open(dir.join("owl.log"))
        {
            let _ = writeln!(f, "{} {event}", util::iso(util::now()));
        }
    }

    /// A mailbox exists; mail can be sent to it.
    pub fn has_inbox(&self, agent: &str) -> bool {
        self.mailbox(agent).join("new").is_dir()
    }

    /// A registry record exists; the agent can be woken.
    pub fn registered(&self, agent: &str) -> bool {
        self.agent_state(agent).join("agent").is_file()
    }

    fn subdirs(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Every registered agent, by name.
    pub fn agents(&self) -> Vec<String> {
        Self::subdirs(&self.state.join("agents"))
            .into_iter()
            .filter(|n| self.registered(n))
            .collect()
    }

    pub fn record(&self, agent: &str) -> Vec<(String, String)> {
        read_kv(&self.agent_state(agent).join("agent"))
    }

    /// Make the mailbox nobody registers, unless it is there.
    pub fn report_box(&self, name: &str) -> Result<()> {
        if self.has_inbox(name) {
            return Ok(());
        }
        self.put(name, &[("owner", "human")])
    }

    /// One key of an agent's record; empty when the key or the agent is absent.
    pub fn get(&self, agent: &str, key: &str) -> String {
        kv(&self.record(agent), key).to_string()
    }

    /// Set keys in an agent's record, creating the agent and its mailbox
    /// when it is new.
    pub fn put(&self, agent: &str, pairs: &[(&str, &str)]) -> Result<()> {
        check_name("agent", agent)?;
        let dir = self.agent_state(agent);
        self.make_dir(&dir)?;
        for folder in ["tmp", "new", "cur"] {
            self.make_dir(&self.mailbox(agent).join(folder))?;
        }
        // Two programs may update one record at the same time; without the
        // lock one would write back the other's old keys.
        let lock = File::create(dir.join(".lock"))?;
        lock.lock()?;
        let mut record = self.record(agent);
        // Mail from before belongs to another agent of this name, or to
        // none (`owl open`).
        if !self.registered(agent) {
            set_kv(&mut record, "since", &util::stamp_now());
        }
        for (key, value) in pairs {
            let key_ok =
                !key.is_empty() && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
            if !key_ok || value.contains('\n') {
                return Err(Error::Usage(format!("bad key=value: {key}={value}")));
            }
            // A path is read later from other working directories.
            if *key == "cwd" && !value.is_empty() {
                set_kv(
                    &mut record,
                    key,
                    &util::realpath_m(Path::new(value)).to_string_lossy(),
                );
            } else {
                set_kv(&mut record, key, value);
            }
        }
        write_atomic(&dir.join("agent"), &format_kv(&record))?;
        Ok(())
    }

    /// Deliver one message to the recipient's mailbox and return its id.
    /// The Maildir way: written and synced in `tmp/`, then renamed into
    /// `new/`, so it is whole and on disk when this returns.
    #[allow(dead_code)] // for add-ons; the mail itself has no call for it
    pub fn send(&self, m: &Outgoing) -> Result<String> {
        self.cast(m, &[m.to])
    }

    /// Deliver one message into several mailboxes: a broadcast. Every copy
    /// has the same id and names `m.to` in its To header.
    pub fn cast(&self, m: &Outgoing, boxes: &[&str]) -> Result<String> {
        check_name("agent", m.from)?;
        // What goes into a header is checked here, so no line can be forged.
        if !m
            .to
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'*')
        {
            return Err(Error::Usage(format!("bad address: {}", m.to)));
        }
        if m.refs.chars().any(char::is_control) {
            return Err(Error::Usage("bad --refs".into()));
        }
        if !m.task.is_empty() {
            check_name("task", m.task)?;
        }
        let kind = m.kind.as_str();
        if m.kind.needs_re() && m.re.is_empty() {
            return Err(Error::Usage(format!("{kind} needs --re")));
        }
        if !m.re.is_empty() && !util::is_uuid(m.re) {
            return Err(Error::Usage(format!("bad --re id: {}", m.re)));
        }
        for to in boxes {
            check_name("agent", to)?;
            if !self.has_inbox(to) {
                return Err(Error::Usage(format!(
                    "unknown agent: {to} (no mailbox {})",
                    self.mailbox(to).display()
                )));
            }
        }
        // The text is cleaned once, here, for every reader. Line ends
        // become \n; any other control character, which could redraw a
        // terminal or pass for a header in a mail tool, is replaced.
        let body: String = m
            .body
            .replace("\r\n", "\n")
            .chars()
            .map(|c| match c {
                '\n' | '\t' => c,
                '\u{2028}' | '\u{2029}' => '\u{fffd}',
                c if c.is_control() => '\u{fffd}',
                c => c,
            })
            .collect();
        // It starts with its first line: that line is its headline.
        let body = body.trim();
        if body.is_empty() {
            return Err(Error::Usage("empty body".into()));
        }
        let id = util::uuid()?;
        let mut text = format!(
            "From: {}@{DOMAIN}\nTo: {}@{DOMAIN}\nDate: {}\nMessage-ID: <{id}@{DOMAIN}>\n",
            m.from,
            m.to,
            util::mail_date(util::now())
        );
        if !m.re.is_empty() {
            text += &format!(
                "In-Reply-To: <{0}@{DOMAIN}>\nReferences: <{0}@{DOMAIN}>\n",
                m.re
            );
        }
        // Nobody types a subject: it is the first line of the text behind
        // kind(task), as in a commit, and is there for mail tools.
        let first: String = body
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim()
            .chars()
            .take(72)
            .collect();
        let scope = if m.task.is_empty() {
            String::new()
        } else {
            format!("({})", m.task)
        };
        text +=
            &format!("Subject: {kind}{scope}: {first}\nX-Owl-Protocol: 4\nX-Owl-Kind: {kind}\n");
        if !m.task.is_empty() {
            text += &format!("X-Owl-Task: {}\n", m.task);
        }
        let refs = m.refs.trim_start_matches('[').trim_end_matches(']');
        if !refs.is_empty() {
            text += &format!("X-Owl-Refs: {}\n", refs.replace(',', ", "));
        }
        if m.quiet {
            text += "X-Owl-Quiet: yes\n";
        }
        text += "MIME-Version: 1.0\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: 8bit\n\n";
        text += body;
        text += "\n";

        // Nanoseconds in the stamp keep same-second sends in order.
        let name = format!("{}-{id}", util::stamp_now());
        for to in boxes {
            let mailbox = self.mailbox(to);
            let (tmp, new) = (mailbox.join("tmp").join(&name), mailbox.join("new"));
            let mut f = File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            fs::rename(&tmp, new.join(&name))?;
            File::open(&new)?.sync_all()?; // the rename itself must survive a crash
        }
        Ok(id)
    }

    /// Unread messages, oldest first.
    pub fn unread(&self, agent: &str) -> Vec<Message> {
        files_in(&self.mailbox(agent).join("new"))
            .into_iter()
            .filter_map(Message::read)
            .collect()
    }

    /// The unread messages somebody is to be woken for.
    pub fn loud(&self, agent: &str) -> Vec<Message> {
        let mut mail = self.unread(agent);
        mail.retain(|m| !m.quiet());
        mail
    }

    pub fn is_unread(&self, agent: &str, id: &str) -> bool {
        files_in(&self.mailbox(agent).join("new"))
            .iter()
            .any(|p| name_and_id(p).is_some_and(|(_, i)| i == id))
    }

    /// The recipient has read it: move it from `new/` to `cur/`, flagged
    /// seen. Another reader may have moved it first; that is fine.
    pub fn mark_read(&self, m: &Message) -> Result<()> {
        let Some(mailbox) = m.path.parent().and_then(Path::parent) else {
            return Ok(());
        };
        match fs::rename(
            &m.path,
            mailbox.join("cur").join(format!("{}{SEEN}", m.name)),
        ) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Take back a message nobody has read (a failed start's hello).
    /// Forget an agent: its record and its mailbox, mail included.
    pub fn remove(&self, agent: &str) -> io::Result<()> {
        for dir in [self.agent_state(agent), self.mailbox(agent)] {
            match fs::remove_dir_all(dir) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// Change keys of an agent that exists. Unlike `put` it never brings
    /// back one that was removed meanwhile.
    #[allow(dead_code)] // for add-ons; the mail itself has no call for it
    pub fn update(&self, agent: &str, pairs: &[(&str, &str)]) -> Result<()> {
        if self.registered(agent) {
            self.put(agent, pairs)
        } else {
            Ok(())
        }
    }

    #[allow(dead_code)] // for add-ons; the mail itself has no call for it
    pub fn retract(&self, agent: &str, id: &str) {
        for p in files_in(&self.mailbox(agent).join("new")) {
            if name_and_id(&p).is_some_and(|(_, i)| i == id) {
                let _ = fs::remove_file(p);
            }
        }
    }

    /// An agent's messages, read or not, whose name sorts at or after `stamp`.
    #[allow(dead_code)] // for add-ons; the mail itself has no call for it
    pub fn inbox_since(&self, agent: &str, stamp: &str) -> Vec<Message> {
        let mailbox = self.mailbox(agent);
        [mailbox.join("new"), mailbox.join("cur")]
            .iter()
            .flat_map(|folder| files_in(folder))
            .filter(|p| name_and_id(p).is_some_and(|(name, _)| name >= stamp))
            .filter_map(Message::read)
            .collect()
    }

    /// Every message file in every mailbox, oldest first: names start with
    /// the stamp, so sorting by name orders all mailboxes together.
    pub fn all_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Self::subdirs(&self.mail)
            .iter()
            .flat_map(|agent| {
                [
                    self.mailbox(agent).join("new"),
                    self.mailbox(agent).join("cur"),
                ]
            })
            .flat_map(|folder| files_in(&folder))
            .collect();
        paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
        paths
    }

    pub fn read(&self, path: &Path) -> Option<Message> {
        Message::read(path.to_path_buf())
    }

    /// Messages whose id starts with `prefix`, in any mailbox.
    pub fn find(&self, prefix: &str) -> Vec<Message> {
        self.all_paths()
            .into_iter()
            .filter(|p| name_and_id(p).is_some_and(|(_, id)| id.starts_with(prefix)))
            .filter_map(Message::read)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_round_trip() {
        for (kind, name) in Kind::ALL {
            assert_eq!(Kind::parse(name).unwrap(), kind);
            assert_eq!(kind.as_str(), name);
        }
        assert!(Kind::parse("shout").is_err());
        assert!(Kind::HelloAck.needs_re() && !Kind::Note.needs_re());
    }

    #[test]
    fn names() {
        assert!(check_name("agent", "w1-a").is_ok());
        for bad in ["", "Lead", "-x", "a_b", "a/b", "a@b"] {
            assert!(check_name("agent", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn records_keep_empty_values() {
        let pairs = parse_kv("kind: codex\npane: \nthread: t-2\n");
        assert_eq!(kv(&pairs, "pane"), "");
        assert_eq!(kv(&pairs, "thread"), "t-2");
        assert_eq!(format_kv(&pairs), "kind: codex\npane: \nthread: t-2\n");
    }

    #[test]
    fn a_message_goes_from_new_to_cur() {
        let root = std::env::temp_dir().join(format!("owl-store-{}", util::uuid().unwrap()));
        let store = Store::at(&root);
        store.put("lead", &[]).unwrap();
        store.put("w1", &[("kind", "codex")]).unwrap();
        // The store is its owner's alone.
        for top in [&store.mail, &store.state] {
            assert_eq!(fs::metadata(top).unwrap().mode() & 0o777, 0o700);
        }
        let question = Outgoing {
            from: "w1",
            to: "lead",
            kind: Kind::Question,
            re: "",
            task: "t1",
            refs: "plan:t1,file:a.rs:4",
            quiet: false,
            body: "\n  \r\nWhich port?\r\nI would take\u{1b}[2J 4700.\n",
        };
        let id = store.send(&question).unwrap();
        assert!(
            fs::read_dir(store.mailbox("lead").join("tmp"))
                .unwrap()
                .next()
                .is_none()
        );
        assert!(store.is_unread("lead", &id));

        let unread = store.unread("lead");
        let m = &unread[0];
        assert_eq!(
            (m.id.as_str(), m.from.as_str(), m.to.as_str()),
            (id.as_str(), "w1", "lead")
        );
        assert_eq!(
            (m.kind.as_str(), m.task.as_str(), m.re.as_str()),
            ("question", "t1", "")
        );
        assert!(
            m.raw.contains("\nSubject: question(t1): Which port?\n"),
            "{}",
            m.raw
        );
        assert!(m.raw.contains("\nX-Owl-Refs: plan:t1, file:a.rs:4\n"));
        // Cleaned when saved: it starts at its first line, and no control
        // character is left but the line ends.
        assert_eq!(m.body(), "Which port?\nI would take\u{fffd}[2J 4700.\n");
        assert_eq!(m.read_at(), None);

        store.mark_read(m).unwrap();
        store.mark_read(m).unwrap(); // a second reader got there first
        assert!(!store.is_unread("lead", &id) && store.unread("lead").is_empty());
        let found = store.find(&id[..8]);
        assert!(found[0].path.to_string_lossy().ends_with(":2,S") && found[0].read_at().is_some());

        let answer = Outgoing {
            from: "lead",
            to: "w1",
            kind: Kind::Answer,
            re: &id,
            task: "",
            refs: "",
            quiet: false,
            body: "4700",
        };
        store.send(&answer).unwrap();
        assert_eq!(store.unread("w1")[0].re, id);
        fs::remove_dir_all(root).unwrap();
    }
}
