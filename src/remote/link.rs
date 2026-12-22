//! The near end: starts `owl serve` over there and writes what it tells
//! into the copy. What it says is data from elsewhere: names are checked
//! before they become paths, and sizes before they are read.

use std::collections::{HashMap, HashSet};
use std::fs::{self, DirBuilder, File};
use std::io::{self, BufReader, Read, Write};
use std::os::unix::fs::DirBuilderExt;
#[cfg(feature = "view")]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use super::{AGENTS, HELLO, LETTER, RECORD, Remote, letter, line, paths};
use crate::error::{Error, Result};
use crate::store::{Store, check_name, format_kv, kv, parse_kv};
use crate::util;

/// Where a remote is.
#[derive(Clone, Debug, PartialEq)]
pub enum Url {
    /// `host` may have a user before it.
    Ssh {
        host: String,
        port: Option<u16>,
        root: Option<String>,
    },
    /// Another root on this machine.
    Path(PathBuf),
}

impl Url {
    /// Without a text it is `ssh <name>`. Host and root become words of a
    /// command, so they hold only signs that stand for themselves there.
    pub fn parse(name: &str, text: Option<&str>) -> Result<Url> {
        let text = text.unwrap_or(name);
        let bad = |what: &str| Error::Usage(format!("bad {what} in {text} (see: owl help remote)"));
        let rest = match text.strip_prefix("ssh://") {
            Some(rest) => rest,
            None if text.contains("://") => return Err(bad("kind of address")),
            // `me@host:/a/root`, as scp and git have it.
            None if text
                .split_once('/')
                .is_some_and(|(host, _)| host.ends_with(':')) =>
            {
                text
            }
            None if text.contains('/') || text.starts_with('.') => {
                let path = util::realpath_m(Path::new(text));
                if !path.is_dir() {
                    return Err(Error::Usage(format!("no such folder: {text}")));
                }
                return Ok(Url::Path(path));
            }
            None => text,
        };
        let (host, root) = match rest.split_once('/') {
            Some((host, root)) => (host, Some(format!("/{root}")).filter(|root| root != "/")),
            None => (rest, None),
        };
        let (host, port) = match host.split_once(':') {
            Some((host, "")) if root.is_some() => (host, None),
            Some((host, port)) => (host, Some(port.parse().map_err(|_| bad("port"))?)),
            None => (host, None),
        };
        let word = |s: &str, more: &[u8]| {
            !s.is_empty()
                && !s.starts_with('-')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b) || more.contains(&b))
        };
        if !host.splitn(2, '@').all(|part| word(part, b"")) {
            return Err(bad("host"));
        }
        if root.as_ref().is_some_and(|root| !word(root, b"/ +,=@")) {
            return Err(bad("path"));
        }
        let host = host.to_string();
        Ok(Url::Ssh { host, port, root })
    }

    pub fn text(&self) -> String {
        match self {
            Url::Path(path) => path.display().to_string(),
            Url::Ssh { host, port, root } => {
                let port = port.map(|port| format!(":{port}")).unwrap_or_default();
                format!("ssh://{host}{port}{}", root.as_deref().unwrap_or(""))
            }
        }
    }

    /// What starts `owl serve` over there.
    fn command(&self) -> io::Result<Command> {
        let (host, port, root) = match self {
            Url::Path(root) => {
                let mut command = Command::new(std::env::current_exe()?);
                command.arg("--root").arg(root).arg("serve");
                return Ok(command);
            }
            Url::Ssh { host, port, root } => (host, port, root),
        };
        let mut command = Command::new("ssh");
        command.arg("-T");
        for option in [
            "BatchMode=yes",
            "ConnectTimeout=5",
            "ServerAliveInterval=5",
            "ServerAliveCountMax=2",
        ] {
            command.args(["-o", option]);
        }
        if let Some(port) = port {
            command.arg("-p").arg(port.to_string());
        }
        let root = root.as_ref().map(|root| format!("--root \"{root}\" "));
        // `sh -c`, for the login shell there may be any; and a shell that
        // is not a login often lacks the folder cargo installs into.
        command.arg("--").arg(host).arg(format!(
            "sh -c 'PATH=\"$PATH:$HOME/.cargo/bin\"; export PATH; exec owl {}serve'",
            root.unwrap_or_default()
        ));
        Ok(command)
    }
}

/// How long the far end may say nothing when it was asked, in seconds.
const SILENCE: u64 = 20;
/// Whether owl is about to end, and how many far ends still run.
static STOP: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// What the far end says, read on a thread of its own, so that waiting
/// for it has an end.
struct Pipe {
    from: Receiver<Vec<u8>>,
    /// What came and was not taken yet, from `at` on.
    came: Vec<u8>,
    at: usize,
}

impl Pipe {
    fn new(mut from: ChildStdout) -> Pipe {
        let (to, receiver) = mpsc::sync_channel(4);
        thread::spawn(move || {
            let mut part = vec![0; 64 << 10];
            while let Ok(size @ 1..) = from.read(&mut part) {
                if to.send(part[..size].to_vec()).is_err() {
                    return;
                }
            }
        });
        Pipe {
            from: receiver,
            came: Vec::new(),
            at: 0,
        }
    }
}

fn writer(mut to: ChildStdin) -> Sender<Vec<u8>> {
    let (sender, said) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        while let Ok(said) = said.recv() {
            if to.write_all(&said).is_err() {
                return;
            }
        }
    });
    sender
}

impl Read for Pipe {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let asked = Instant::now();
        while self.at == self.came.len() {
            match self.from.recv_timeout(Duration::from_millis(100)) {
                Ok(came) => (self.came, self.at) = (came, 0),
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
                Err(RecvTimeoutError::Timeout) if STOP.load(Ordering::SeqCst) => {
                    return Err(io::Error::other("owl ends"));
                }
                Err(RecvTimeoutError::Timeout) if asked.elapsed().as_secs() >= SILENCE => {
                    let said = format!("no answer for {SILENCE} s");
                    return Err(io::Error::new(io::ErrorKind::TimedOut, said));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        let size = (&self.came[self.at..]).read(into)?;
        self.at += size;
        Ok(size)
    }
}

/// `owl serve` at work over there.
pub struct Far {
    child: Child,
    /// What it is to be told, written on a thread of its own: it may not
    /// read. `None` once it was closed.
    to: Option<Sender<Vec<u8>>>,
    from: BufReader<Pipe>,
    /// Whether it was told what the copy holds.
    said: bool,
    /// Each agent as the copy has it, so that only a change is written.
    agents: HashMap<String, (u64, bool, String)>,
}

impl Drop for Far {
    fn drop(&mut self) {
        self.to = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Far {
    /// Connect. The error is for the user: what is wrong with `name`, and
    /// what helps.
    pub fn open(url: &Url, name: &str) -> std::result::Result<Far, String> {
        let mut child = url
            .command()
            .and_then(|mut command| {
                command
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
            })
            .map_err(|e| match (url, e.kind()) {
                (Url::Ssh { .. }, io::ErrorKind::NotFound) => "ssh is not installed here".into(),
                _ => format!("{name}: {e}"),
            })?;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(to), Some(from), Some(pipe)) = pipes else {
            return Err(format!("{name}: no pipe to it"));
        };
        // Read to its end, or a talkative far end would stop on it.
        let errors = Arc::new(Mutex::new(Vec::new()));
        let said = Arc::clone(&errors);
        let reader = thread::spawn(move || {
            let mut pipe = pipe;
            let mut part = [0; 4096];
            while let Ok(size @ 1..) = pipe.read(&mut part) {
                if let Ok(mut said) = said.lock()
                    && said.len() < 64 << 10
                {
                    said.extend_from_slice(&part[..size]);
                }
            }
        });
        LIVE.fetch_add(1, Ordering::SeqCst);
        let mut far = Far {
            child,
            to: Some(writer(to)),
            from: BufReader::new(Pipe::new(from)),
            said: false,
            agents: HashMap::new(),
        };
        let mut silent = false;
        // What a shell prints when it starts may come before.
        for _ in 0..100 {
            match line(&mut far.from) {
                Ok(Some(said)) if said.starts_with(HELLO) => return Ok(far),
                Ok(Some(said)) if said.starts_with("owl serve ") => {
                    return Err(format!(
                        "{name} has an owl that speaks another way: use the same version on both machines"
                    ));
                }
                Ok(Some(_)) => {}
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                    // One that ended and left something at work is not
                    // silent: its code says why.
                    silent = matches!(far.child.try_wait(), Ok(None));
                    break;
                }
                Err(_) if STOP.load(Ordering::SeqCst) => return Err("owl ends".into()),
                Ok(None) | Err(_) => break,
            }
        }
        if silent {
            return Err(format!("{name} did not answer within {SILENCE} s"));
        }
        far.to = None;
        // Its output has ended, so it is about to; its code says why.
        for _ in 0..20 {
            if !matches!(far.child.try_wait(), Ok(None)) {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = far.child.kill();
        let code = far.child.wait().ok().and_then(|status| status.code());
        // Something it left running may hold the pipe open.
        for _ in 0..20 {
            if reader.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let said = errors.lock().map(|said| said.clone()).unwrap_or_default();
        Err(explain(url, name, code, &String::from_utf8_lossy(&said)))
    }

    /// Ask what is new and bring the copy up to date.
    /// `held` says whether the copy is still ours to write to.
    pub fn look(&mut self, remote: &Remote, held: &dyn Fn() -> bool) -> io::Result<()> {
        let copy = remote.copy();
        let to = self.to.as_ref().ok_or_else(|| io::Error::other("closed"))?;
        // ponytail: the 20 s for an answer hold for sending this list as
        // well, 70 bytes a letter. A longer wait when a link is that slow.
        let mut ask = Vec::new();
        if !self.said {
            let have = paths(&copy);
            let have: Vec<&String> = have.iter().filter(|path| letter(path).is_some()).collect();
            writeln!(ask, "have {}", have.len())?;
            for path in have {
                writeln!(ask, "{path}")?;
            }
            self.said = true;
        }
        writeln!(ask, "look")?;
        to.send(ask)
            .map_err(|_| io::Error::other("the connection ended"))?;
        take(&mut self.from, remote, &copy, &mut self.agents, held)
    }
}

/// The same version as here, which may be one that is not installed
/// unless it is asked for.
const INSTALL: &str = concat!(
    "cargo install owlpost --version ",
    env!("CARGO_PKG_VERSION")
);

/// What went wrong before owl answered over there, and what helps.
fn explain(url: &Url, name: &str, code: Option<i32>, said: &str) -> String {
    let last = said.lines().rev().map(str::trim).find(|l| !l.is_empty());
    let last: String = last
        .unwrap_or("it ended without a word")
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    let Url::Ssh { host, .. } = url else {
        return format!("{name}: {last}");
    };
    let has = |part: &str| said.contains(part);
    let help = if has("IDENTIFICATION HAS CHANGED") {
        format!(
            "its host key has CHANGED: another machine may be posing as it. `ssh {host}` says more; do not go on until you know why"
        )
    } else if has("Host key verification failed") {
        format!("its host key is not known here: run `ssh {host}` once and accept it")
    } else if has("Permission denied") {
        format!(
            "it asks for a password or knows no key of yours: `ssh-copy-id {host}`, until `ssh {host} true` asks nothing"
        )
    } else if has("Could not resolve") {
        format!(
            "no host {host} is known: give the address, `owl remote add {name} me@host`, or put it in ~/.ssh/config"
        )
    } else if code == Some(127) || has("owl: not found") || has("owl: command not found") {
        format!("there is no owl on it: `{INSTALL}` there")
    } else if has("unknown command: serve") {
        format!("its owl is older than 0.8.0: `{INSTALL}` there")
    } else if code == Some(255) {
        "ssh does not get there".into()
    } else {
        "owl does not start there".into()
    };
    format!("{name}: {help} ({last})")
}

fn wrong(what: &str, said: &str) -> io::Error {
    let said: String = said.chars().filter(|c| !c.is_control()).take(80).collect();
    io::Error::other(format!("it sent {what} owl does not take: {said}"))
}

/// A time over there as one of our clock. Far from now it is no time.
fn stamp(file: &File, at: u64, ahead: i64) -> io::Result<()> {
    let at = at.saturating_add_signed(ahead).min(1 << 36);
    file.set_modified(UNIX_EPOCH + Duration::from_secs(at))
}

/// One answer, up to its `end`, into the copy.
fn take(
    from: &mut impl io::BufRead,
    remote: &Remote,
    copy: &Store,
    known: &mut HashMap<String, (u64, bool, String)>,
    held: &dyn Fn() -> bool,
) -> io::Result<()> {
    let mut ahead = 0i64;
    let mut there: HashSet<String> = HashSet::new();
    let mut touched = Instant::now();
    let seen = || File::create(remote.dir.join("seen")).map(drop);
    loop {
        let said = line(from)?.ok_or_else(|| io::Error::other("the connection ended"))?;
        if !held() {
            return Err(io::Error::other("the remote was removed"));
        }
        let words: Vec<&str> = said.split(' ').collect();
        let number = |text: &str| text.parse::<u64>().map_err(|_| wrong("a number", text));
        match words[..] {
            ["now", now] => {
                let gap = util::now() as i64 - number(now)?.min(1 << 36) as i64;
                // A second is the way of the answer, not of the clocks.
                ahead = if gap.abs() > 1 { gap } else { 0 };
            }
            ["agent", name, beat, listens, size] => {
                let (beat, size) = (number(beat)?, number(size)?);
                if check_name("agent", name).is_err() || size > RECORD {
                    return Err(wrong("an agent", name));
                }
                let mut record = vec![0; size as usize];
                from.read_exact(&mut record)?;
                let record = record_of(&String::from_utf8_lossy(&record));
                agent(remote, name, (beat, listens == "on", record), ahead, known)?;
                there.insert(name.to_string());
                if there.len() > AGENTS {
                    return Err(wrong("more agents than", &AGENTS.to_string()));
                }
            }
            ["move", was, is] if letter(was).is_some() && letter(was) == letter(is) => {
                let is = copy.mail.join(is);
                make(&remote.dir, is.parent())?;
                fs::rename(copy.mail.join(was), is)?;
            }
            ["gone", path] if letter(path).is_some() => {
                match fs::remove_file(copy.mail.join(path)) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
            ["mail", path, at, size] if letter(path).is_some() => {
                let (at, size) = (number(at)?, number(size)?);
                if size > LETTER {
                    return Err(wrong("a letter", path));
                }
                // Beside the mailboxes until it is whole.
                let side = remote.dir.join("incoming");
                let mut file = File::create(&side)?;
                if io::copy(&mut from.take(size), &mut file)? != size {
                    return Err(io::Error::other("the connection ended"));
                }
                stamp(&file, at, ahead)?;
                let path = copy.mail.join(path);
                make(&remote.dir, path.parent())?;
                fs::rename(side, path)?;
                // The first answer is long, but it is an answer.
                if touched.elapsed() > Duration::from_secs(1) {
                    touched = Instant::now();
                    seen()?;
                }
            }
            ["end"] => break,
            _ => return Err(wrong("a line", &said)),
        }
    }
    for name in copy.agents() {
        if !there.contains(&name) {
            known.remove(&name);
            fs::remove_dir_all(copy.state.join("agents").join(name))?;
        }
    }
    seen()
}

/// Make a folder of the copy, step by step from the copy's own, which is
/// not made: when that is gone, the remote was removed.
fn make(copy: &Path, dir: Option<&Path>) -> io::Result<()> {
    let Some(dir) = dir.filter(|dir| !dir.is_dir()) else {
        return Ok(());
    };
    let mut at = copy.to_path_buf();
    for step in dir.strip_prefix(copy).map_err(io::Error::other)? {
        at.push(step);
        match DirBuilder::new().mode(0o700).create(&at) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// What the viewer needs of a record, as far as it is what it should be.
fn record_of(text: &str) -> String {
    let record = parse_kv(text);
    let keep = ["repo", "state", "lead", "notify", "health", "task"].map(|key| {
        let value: String = kv(&record, key)
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        (key.to_string(), value)
    });
    format_kv(&keep)
}

fn agent(
    remote: &Remote,
    name: &str,
    now: (u64, bool, String),
    ahead: i64,
    known: &mut HashMap<String, (u64, bool, String)>,
) -> io::Result<()> {
    let was = known.get(name);
    if was == Some(&now) {
        return Ok(());
    }
    let (beat, listens, record) = &now;
    let dir = remote.copy().state.join("agents").join(name);
    if was.is_none_or(|was| was.2 != *record) {
        make(&remote.dir, Some(&dir))?;
        fs::write(dir.join("agent.new"), record)?;
        fs::rename(dir.join("agent.new"), dir.join("agent"))?;
    }
    if *beat > 0 {
        let mut file = File::create(dir.join("watch"))?;
        file.write_all(if *listens { b"on\n" } else { b"off\n" })?;
        stamp(&file, *beat, ahead)?;
    }
    known.insert(name.to_string(), now);
    Ok(())
}

/// Wait, unless owl is about to end.
#[cfg(feature = "view")]
fn nap(secs: u64) {
    let until = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < until && !STOP.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(100));
    }
}

/// End every far end, and wait for that, though not for long.
#[cfg(feature = "view")]
pub fn stop() {
    STOP.store(true, Ordering::SeqCst);
    for _ in 0..40 {
        if LIVE.load(Ordering::SeqCst) == 0 {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

/// Keep the copy up to date whenever the remote is there. One at a
/// time: a second viewer reads the copy the first one keeps.
#[cfg(feature = "view")]
pub fn follow(remote: &Remote) {
    // It waits longer each time in vain: a machine that is off is not
    // asked all day, and none takes it for an attack.
    let mut pause = 3;
    let path = remote.dir.join("lock");
    while !STOP.load(Ordering::SeqCst) {
        // It was removed, and may be added again.
        if !remote.dir.join("remote").is_file() {
            nap(3);
            continue;
        }
        let lock = File::options().create(true).append(true).open(&path);
        let Some(lock) = lock.ok().filter(|lock| lock.try_lock().is_ok()) else {
            nap(3);
            continue;
        };
        // Not when the remote was removed, nor when it was added again:
        // then the lock there is another file.
        let held = || match (lock.metadata(), fs::metadata(&path)) {
            (Ok(ours), Ok(there)) => ours.ino() == there.ino(),
            _ => false,
        };
        let mut keep = || -> std::result::Result<(), String> {
            let url = remote.url().map_err(|e| e.to_string())?;
            let mut far = Far::open(&url, &remote.name)?;
            while held() && !STOP.load(Ordering::SeqCst) {
                far.look(remote, &held)
                    .map_err(|e| format!("{}: {e}", remote.name))?;
                let _ = fs::remove_file(remote.dir.join("error"));
                pause = 3;
                nap(1);
            }
            Ok(())
        };
        if let Err(why) = keep()
            && held()
            && !STOP.load(Ordering::SeqCst)
        {
            let _ = fs::write(remote.dir.join("error"), why + "\n");
            nap(pause);
            pause = (pause * 2).min(60);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{by_letter, serve};
    use super::*;

    const FILE: &str = "20261222T080000.1-01a17749-a15e-7451-8311-800d5568469b";

    fn remote() -> Remote {
        let id = util::uuid().unwrap();
        let dir = std::env::temp_dir().join(format!("owl-link-{id}"));
        fs::create_dir(&dir).unwrap();
        let name = "box".into();
        Remote { name, dir }
    }

    fn told(remote: &Remote, said: &str) -> io::Result<()> {
        let mut known = HashMap::new();
        take(
            &mut said.as_bytes(),
            remote,
            &remote.copy(),
            &mut known,
            &|| true,
        )
    }

    #[test]
    fn an_answer_becomes_a_copy_with_our_clock() {
        let remote = remote();
        let copy = remote.copy();
        // Its clock is an hour behind.
        let then = util::now() - 3600;
        let record = "repo: atlas\nstate: ok\nlead: lead\nnotify: \ncwd: /x\n";
        let (size, new, cur) = (
            record.len(),
            format!("w1/new/{FILE}"),
            format!("w1/cur/{FILE}:2,S"),
        );
        let agent = format!("agent w1 {then} on {size}\n{record}");
        told(
            &remote,
            &format!("now {then}\n{agent}mail {new} {then} 5\nhelloend\n"),
        )
        .unwrap();
        assert!(copy.listening("w1") && copy.get("w1", "repo") == "atlas");
        assert_eq!(copy.get("w1", "cwd"), "");
        let age = util::now() - util::mtime_secs(&copy.mail.join(&new));
        assert!(age < 5, "{age}");
        // It is read, then forgotten with its agent.
        told(
            &remote,
            &format!("now {then}\n{agent}move {new} {cur}\nend\n"),
        )
        .unwrap();
        assert_eq!(fs::read(copy.mail.join(&cur)).unwrap(), b"hello");
        told(&remote, &format!("now {then}\ngone {cur}\nend\n")).unwrap();
        assert!(copy.all_paths().is_empty() && copy.agents().is_empty());
        fs::remove_dir_all(remote.dir).unwrap();
    }

    #[test]
    fn a_copy_that_was_removed_is_not_made_again() {
        let remote = remote();
        fs::remove_dir(&remote.dir).unwrap();
        let said = format!("now 1\nagent w1 1 on 0\nmail w1/new/{FILE} 1 1\nxend\n");
        let copy = remote.copy();
        let mut known = HashMap::new();
        let taken = take(&mut said.as_bytes(), &remote, &copy, &mut known, &|| true);
        assert!(taken.is_err() && !remote.dir.exists());
        // Nor between the look whether it is there and the write.
        let new = copy.mail.join("w1/new");
        assert!(make(&remote.dir, Some(&new)).is_err() && !remote.dir.exists());
    }

    #[test]
    fn a_cut_anywhere_loses_nothing_and_doubles_nothing() {
        let (far, near) = (remote(), remote());
        let store = far.copy();
        for (agent, folder, flag) in [("w1", "new", ""), ("w2", "cur", ":2,S")] {
            let dir = store.mail.join(agent).join(folder);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("{FILE}{flag}")), format!("to {agent}")).unwrap();
        }
        let copy = near.copy();
        let all = |store: &Store| -> Vec<(String, Vec<u8>)> {
            let read = |path: String| (path.clone(), fs::read(store.mail.join(path)).unwrap());
            paths(store).into_iter().map(read).collect()
        };
        // What the far end says to a copy as it is now.
        let answer = || {
            let have = paths(&copy);
            let mut told = by_letter(have.iter().map(String::as_str));
            let mut said = b"now 1\n".to_vec();
            serve::mail(&store, &mut told, &mut said).unwrap();
            said.extend(b"end\n");
            said
        };
        let take = |said: &[u8]| take(&mut &said[..], &near, &copy, &mut HashMap::new(), &|| true);
        for cut in 0..answer().len() {
            let _ = fs::remove_dir_all(&copy.mail);
            assert!(take(&answer()[..cut]).is_err(), "{cut}");
            take(&answer()).unwrap();
            assert_eq!(all(&copy), all(&store), "{cut}");
        }
        fs::remove_dir_all(far.dir).unwrap();
        fs::remove_dir_all(near.dir).unwrap();
    }

    #[test]
    fn nothing_is_written_outside_the_copy_or_without_bound() {
        let remote = remote();
        for bad in [
            format!("mail ../new/{FILE} 1 1\nxend\n"),
            format!("mail w1/new/../../../{FILE} 1 1\nxend\n"),
            format!("mail w1/new/{FILE} 1 99999999999\nx"),
            format!("mail w1/new/{FILE} 1 10\ncut"),
            format!("move w1/new/{FILE} ../x\nend\n"),
            "gone ../../remote\nend\n".into(),
            "agent ../x 1 on 1\nxend\n".into(),
            "agent w1 1 on 9999999\nx".into(),
            "agent w1 -1 on 1\nx".into(),
            "x".repeat(1 << 20),
            "what\n".into(),
        ] {
            assert!(
                told(&remote, &bad).is_err(),
                "{}",
                &bad[..40.min(bad.len())]
            );
        }
        assert!(remote.copy().all_paths().is_empty());
        let mut left: Vec<_> = fs::read_dir(&remote.dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        left.retain(|name| name != "incoming" && name != "mail");
        assert!(left.is_empty(), "{left:?}");
        fs::remove_dir_all(remote.dir).unwrap();
    }

    #[test]
    fn an_address_is_a_host_or_a_folder() {
        let text = |url: &str| Url::parse("box", Some(url)).map(|url| url.text());
        assert_eq!(Url::parse("box", None).unwrap().text(), "ssh://box");
        assert_eq!(text("me@host").unwrap(), "ssh://me@host");
        assert_eq!(text("me@host:/srv/owl").unwrap(), "ssh://me@host/srv/owl");
        for same in ["ssh://me@host:2222", "ssh://host/srv/owl", "/"] {
            assert_eq!(text(same).unwrap(), same);
        }
        for bad in [
            "-oProxyCommand=x",
            "ssh://-oProxyCommand=x",
            "ssh://me@-x",
            "ssh://a;b",
            "ssh://host:x",
            "ssh://host/a'b",
            "ssh://host/$(x)",
            "ssh://",
            "",
            "http://host",
            "/no/such/folder",
        ] {
            assert!(text(bad).is_err(), "{bad}");
        }
    }
}
