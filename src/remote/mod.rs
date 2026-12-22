//! Remotes: the mail of another machine, as git has remotes. `owl remote
//! add box` keeps a copy of its store beside our own state, `owl view`
//! shows it. It only reads; the far end is `owl serve`, started by ssh.
//!
//! What the two say to each other, in lines, with bytes after those that
//! name a length:
//!
//! ```text
//! far   owl serve 1 0.8.0
//! near  have 1                  what the copy holds, a path a line
//! near  w1/new/<file>
//! near  look                    once a second
//! far   now <seconds>           its clock
//! far   agent w1 <beat> on 57   then 57 bytes of its record
//! far   move w1/new/<file> w1/cur/<file>:2,S
//! far   gone w1/cur/<file>:2,S
//! far   mail w1/new/<file> <mtime> 812     then 812 bytes
//! far   end
//! ```

mod link;
mod serve;

use std::fs::{self, DirBuilder, File};
use std::io::{self, BufRead, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
#[cfg(feature = "view")]
use std::thread;

use crate::cli::{Args, Ctx};
use crate::error::{Error, Result};
use crate::help::{Command, page};
use crate::store::{Store, check_name, kv, read_kv};
use crate::{out, util};
use link::{Far, Url};

/// What the mail's front page says about remotes.
pub const ABOUT: &str = "\
Another machine
  remote ...         add box: `owl view` then shows the mail of box as well

";

const PAGE: Command = Command {
    name: "remote",
    usage: "owl remote add <name> [<url>]\n       owl remote ls\n       owl remote rm <name>",
    detail: "\
A remote is the owl of another machine. Once it is added, `owl view` shows its
rooms below your own, for reading: nothing there changes, and nobody there is
woken. Both machines need owl 0.8.0.

  add <name> [<url>]   connect, and keep the remote when that works. If it does
                       not, owl says what to do about it.
  ls                   the remotes, and when each last answered
  rm <name>            forget one, with the copy of its mail

  <url>   left out: `ssh <name>`, as your ~/.ssh/config has it
          me@host, me@host:/a/root, ssh://me@host:2222/a/root    through ssh
          /a/root                                 another root on this machine

ssh must get in without asking for a password: owl never stops to ask.

What is copied is all mail and the state of each agent. The copy lies in
remotes/<name>/ in the state folder (`owl help files`), for you alone. It is
brought up to date while `owl view` runs. A message over 32 MB is left out.

The far end is `owl serve`, which ssh starts and which only reads. To let a key
do nothing else, write before it in ~/.ssh/authorized_keys over there:
  command=\"~/.cargo/bin/owl serve\",restrict
Such a key gets that store whatever root the <url> names; for another one,
write `owl --root /a/root serve` there.

Examples:
  owl remote add box
  owl view               # your rooms and those of box
  owl view box           # those of box alone",
};

/// The first words of the far end, and the version of what they say.
const HELLO: &str = "owl serve 1 ";
/// The longest line, letter and record taken from the far end.
const LINE: u64 = 8 << 10;
const LETTER: u64 = 32 << 20;
const RECORD: u64 = 4 << 10;
/// The most agents.
const AGENTS: usize = 10_000;

/// `owl remote ...` and `owl serve`: `argv` starts with the subcommand.
/// Reports its own errors and returns the exit code.
pub fn run(argv: &[String]) -> u8 {
    match command(argv) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("owl remote: {e}");
            if matches!(e, Error::Syntax(_)) {
                eprintln!("usage: {}\n(more: owl help remote)", PAGE.usage);
            }
            e.code()
        }
    }
}

fn command(argv: &[String]) -> Result<()> {
    let help = |arg: &String| matches!(arg.as_str(), "--help" | "-h");
    if argv.first().is_some_and(|arg| arg == "help") || argv.iter().any(help) {
        out!("{}", page(&PAGE));
        return Ok(());
    }
    let args = Args::parse(argv, &[], &[])?;
    let store = Ctx::new(&args).store;
    if args.pos.first().is_some_and(|word| word != "serve") {
        sweep(&store);
    }
    match args.pos(0, "a remote command: add, ls or rm")? {
        "serve" => {
            args.at_most(1)?;
            serve::run(&store)
        }
        "ls" => {
            args.at_most(1)?;
            ls(&store);
            Ok(())
        }
        "add" => {
            args.at_most(3)?;
            let name = args.pos(1, "<name>")?;
            add(&store, name, args.pos.get(2).map(String::as_str))
        }
        "rm" => {
            args.at_most(2)?;
            let name = args.pos(1, "<name>")?;
            let remote = named(&store, name)?;
            remote.remove()?;
            out!("forgot {name} and the copy of its mail");
            Ok(())
        }
        other => Err(Error::Syntax(format!("unknown remote command: {other}"))),
    }
}

/// One remote, and where its copy is.
struct Remote {
    name: String,
    dir: PathBuf,
}

/// The copies of the remotes, or of that one alone, by name.
#[cfg(feature = "view")]
pub fn copies(store: &Store, one: Option<&str>) -> Result<Vec<(String, Store)>> {
    let remotes = match one {
        Some(name) => vec![named(store, name)?],
        None => all(store),
    };
    Ok(remotes
        .into_iter()
        .map(|remote| (remote.name.clone(), remote.copy()))
        .collect())
}

/// The same, and each is brought up to date from now on, on a thread of
/// its own: one that does not answer keeps nobody waiting.
#[cfg(feature = "view")]
pub fn follow(store: &Store, one: Option<&str>) -> Result<Vec<(String, Store)>> {
    let copies = copies(store, one)?;
    for (name, _) in &copies {
        let remote = named(store, name)?;
        thread::spawn(move || link::follow(&remote));
    }
    Ok(copies)
}

/// End what `follow` started, so that no ssh stays behind.
#[cfg(feature = "view")]
pub fn stop() {
    link::stop();
}

/// How long the remote of a copy has not answered, in seconds; `None`
/// when it does, or when it was forgotten.
#[cfg(feature = "view")]
pub fn away(copy: &Store) -> Option<u64> {
    let dir = copy.state.parent()?;
    let ago = util::now().saturating_sub(util::mtime_secs(&dir.join("seen")));
    (ago > 10 && dir.join("remote").is_file()).then_some(ago)
}

/// The remotes of a store, by name.
fn all(store: &Store) -> Vec<Remote> {
    let dir = store.state.join("remotes");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("remote").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| check_name("remote", name).is_ok())
        .collect();
    names.sort();
    let remote = |name: String| Remote {
        dir: dir.join(&name),
        name,
    };
    names.into_iter().map(remote).collect()
}

/// The remote of that name.
fn named(store: &Store, name: &str) -> Result<Remote> {
    let mut remotes = all(store);
    match remotes.iter().position(|remote| remote.name == name) {
        Some(at) => Ok(remotes.swap_remove(at)),
        None => Err(Error::Usage(format!(
            "no remote {name} (see: owl remote ls; owl remote add {name})"
        ))),
    }
}

impl Remote {
    /// The copy, which is laid out as a store.
    fn copy(&self) -> Store {
        Store::at(&self.dir)
    }

    fn url(&self) -> Result<Url> {
        let record = read_kv(&self.dir.join("remote"));
        Url::parse(&self.name, Some(kv(&record, "url")))
    }

    /// It is moved out of the way first: a viewer that is writing to it
    /// finds it gone and stops, and nothing is added to what is deleted.
    fn remove(&self) -> Result<()> {
        let away = self.dir.with_file_name(format!(".{}", util::uuid()?));
        fs::rename(&self.dir, &away)?;
        Ok(erase(&away)?)
    }
}

/// Delete a copy, its lock after all mail: cut off, `sweep` goes on.
fn erase(dir: &Path) -> io::Result<()> {
    let _ = fs::remove_file(dir.join("incoming"));
    for part in ["mail", "state"] {
        match fs::remove_dir_all(dir.join(part)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    fs::remove_dir_all(dir)
}

/// Delete what an `add` or `rm` that was cut off left. One that is at
/// work holds the lock.
fn sweep(store: &Store) {
    let left = fs::read_dir(store.state.join("remotes"));
    for entry in left.into_iter().flatten().flatten() {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        let lock = File::open(entry.path().join("lock"));
        if hidden && lock.is_ok_and(|lock| lock.try_lock().is_ok()) {
            let _ = erase(&entry.path());
        }
    }
}

/// Connect, and keep the remote only if that works.
fn add(store: &Store, name: &str, url: Option<&str>) -> Result<()> {
    check_name("remote", name)?;
    if let Ok(there) = named(store, name) {
        return Err(Error::Usage(format!(
            "{name} is there already: {} (owl remote rm {name} forgets it)",
            there.url()?.text()
        )));
    }
    let url = Url::parse(name, url)?;
    let mut far = Far::open(&url, name).map_err(Error::Failed)?;
    let remotes = store.state.join("remotes");
    store.make_dir(&remotes)?;
    // Beside its place until the copy is whole.
    let mut remote = Remote {
        name: name.to_string(),
        dir: remotes.join(format!(".{}", util::uuid()?)),
    };
    DirBuilder::new().mode(0o700).create(&remote.dir)?;
    let lock = File::create(remote.dir.join("lock"))?;
    lock.lock()?;
    let place = remotes.join(name);
    let copied = far
        .look(&remote, &|| true)
        .and_then(|()| fs::write(remote.dir.join("remote"), format!("url: {}\n", url.text())))
        .and_then(|()| fs::rename(&remote.dir, &place));
    if let Err(e) = copied {
        let _ = fs::remove_dir_all(&remote.dir);
        return Err(Error::Failed(format!("{name}: {e}")));
    }
    remote.dir = place;
    let copy = remote.copy();
    out!(
        "added {name} ({}): {} agents, {} messages. `owl view` shows them.",
        url.text(),
        copy.agents().len(),
        copy.all_paths().len()
    );
    Ok(())
}

fn ls(store: &Store) {
    let remotes = all(store);
    if remotes.is_empty() {
        out!("no remotes (owl remote add <name>)");
    }
    for remote in remotes {
        let record = read_kv(&remote.dir.join("remote"));
        let url = kv(&record, "url");
        let copy = remote.copy();
        let ago = util::now().saturating_sub(util::mtime_secs(&remote.dir.join("seen")));
        out!(
            "{}  {url}  {} agents, {} messages, {} ago",
            remote.name,
            copy.agents().len(),
            copy.all_paths().len(),
            util::age(ago)
        );
        if let Ok(why) = fs::read_to_string(remote.dir.join("error")) {
            out!("  {}", why.trim());
        }
    }
}

/// The next line, without its end; `None` at the end of the input.
fn line(input: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    input.take(LINE).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    // Cut off, by its length or by the end of the connection.
    if line.pop() != Some(b'\n') {
        return Err(io::Error::other("a line that does not end"));
    }
    Ok(Some(String::from_utf8_lossy(&line).into_owned()))
}

/// The path of a letter below the mail folder, taken apart:
/// `<agent>/<new or cur>/<file>` with its mailbox and the file's name
/// without flags. `None` for any other path: it is used as one.
fn letter(path: &str) -> Option<(&str, &str)> {
    let mut parts = path.split('/');
    let (agent, folder, file) = (parts.next()?, parts.next()?, parts.next()?);
    let name = file.split(':').next()?;
    let id = name.get(name.len().checked_sub(36)?..)?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b".-_:,".contains(&b);
    (parts.next().is_none()
        && check_name("agent", agent).is_ok()
        && matches!(folder, "new" | "cur")
        && !file.starts_with('.')
        && file.bytes().all(plain)
        && util::is_uuid(id))
    .then_some((agent, name))
}

/// Each letter by its mailbox and name, and where it is now. One that is
/// read moves, and keeps both.
fn by_letter<'a>(
    paths: impl Iterator<Item = &'a str>,
) -> std::collections::HashMap<(String, String), String> {
    paths
        .filter_map(|path| {
            let (agent, name) = letter(path)?;
            Some(((agent.to_string(), name.to_string()), path.to_string()))
        })
        .collect()
}

/// The letters of a store as `letter` takes them.
fn paths(store: &Store) -> Vec<String> {
    let below = |path: PathBuf| Some(path.strip_prefix(&store.mail).ok()?.to_str()?.to_string());
    store.all_paths().into_iter().filter_map(below).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_letter_in_a_mailbox_is_a_path() {
        let id = "01a17749-a15e-7451-8311-800d5568469b";
        let file = format!("20261222T080000.123-{id}");
        assert_eq!(
            letter(&format!("w1/cur/{file}:2,S")),
            Some(("w1", file.as_str()))
        );
        for bad in [
            format!("../new/{file}"),
            format!("w1/../{file}"),
            format!("w1/new/../{file}"),
            format!("/w1/new/{file}"),
            format!("w1/tmp/{file}"),
            format!("w1/new/.{file}"),
            format!("w1/new/a b{file}"),
            "w1/new/short".into(),
            "w1/new".into(),
            String::new(),
        ] {
            assert_eq!(letter(&bad), None, "{bad}");
        }
    }

    #[test]
    fn a_line_is_bounded() {
        assert_eq!(line(&mut &b"look\n"[..]).unwrap().unwrap(), "look");
        assert!(line(&mut &b""[..]).unwrap().is_none());
        assert!(line(&mut &b"cut"[..]).is_err());
        assert!(line(&mut &vec![b'x'; 1 << 20][..]).is_err());
    }
}
