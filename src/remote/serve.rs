//! The far end: tells whoever is on the other side of stdin and stdout
//! what is new in this store. It only reads.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::UNIX_EPOCH;

use super::{HELLO, LETTER, RECORD, by_letter, letter, line, paths};
use crate::cli::repository;
use crate::error::{Error, Result};
use crate::store::{Store, check_name, kv};
use crate::util;

pub fn run(store: &Store) -> Result<()> {
    let mut input = BufReader::new(io::stdin().lock());
    let mut to = BufWriter::new(io::stdout().lock());
    writeln!(to, "{HELLO}{}", env!("CARGO_PKG_VERSION"))?;
    to.flush()?;
    let (mut told, mut folders, mut looks) = (HashMap::new(), HashMap::new(), 0u64);
    while let Some(asked) = line(&mut input)? {
        match asked.split_once(' ') {
            Some(("have", count)) => {
                let count: usize = count.parse().map_err(|_| unread(&asked))?;
                for _ in 0..count {
                    let path = line(&mut input)?.unwrap_or_default();
                    let (agent, name) = letter(&path).ok_or_else(|| unread(&path))?;
                    told.insert((agent.to_string(), name.to_string()), path.clone());
                }
            }
            None if asked == "look" => {
                // A folder may become a repository meanwhile.
                if looks % 60 == 0 {
                    folders.clear();
                }
                looks += 1;
                // At once: what comes next takes time, and the near end
                // would take that for a difference of the clocks.
                writeln!(to, "now {}", util::now())?;
                to.flush()?;
                agents(store, &mut folders, &mut to)?;
                mail(store, &mut told, &mut to)?;
                writeln!(to, "end")?;
                to.flush()?;
            }
            _ => return Err(unread(&asked)),
        }
    }
    Ok(())
}

fn unread(line: &str) -> Error {
    Error::Failed(format!("serve: not understood: {line:?}"))
}

/// Every agent, each time: when it last listened changes with each look.
fn agents(
    store: &Store,
    folders: &mut HashMap<String, Option<String>>,
    to: &mut impl Write,
) -> io::Result<()> {
    for name in store.agents() {
        if check_name("agent", &name).is_err() {
            continue;
        }
        let record = store.record(&name);
        let cwd = kv(&record, "cwd").to_string();
        let asked = folders.len();
        let repo = folders
            .entry(cwd)
            .or_insert_with_key(|cwd| repository(cwd))
            .clone();
        // git may be slow, and the near end does not wait for ever.
        if folders.len() > asked {
            to.flush()?;
        }
        let mut said = format!("repo: {}\n", repo.unwrap_or_default());
        for key in ["state", "lead", "notify", "health", "task"] {
            said += &format!("{key}: {}\n", kv(&record, key));
        }
        if said.len() as u64 > RECORD {
            continue;
        }
        let listens = if store.listening(&name) { "on" } else { "off" };
        let beat = store.last_beat(&name);
        write!(to, "agent {name} {beat} {listens} {}\n{said}", said.len())?;
    }
    Ok(())
}

/// When a letter was written, and its text: from one handle, for its path
/// may move meanwhile. `None` for what cannot be read or is too long.
fn read(path: &Path) -> Option<(u64, Vec<u8>)> {
    let mut file = File::open(path).ok()?;
    let about = file.metadata().ok()?;
    if !about.is_file() || about.len() > LETTER {
        return None;
    }
    let at = about.modified().ok()?.duration_since(UNIX_EPOCH);
    let mut text = Vec::new();
    file.read_to_end(&mut text).ok()?;
    Some((at.map_or(0, |at| at.as_secs()), text))
}

/// The letters that came, moved or went since the last look.
pub fn mail(
    store: &Store,
    told: &mut HashMap<(String, String), String>,
    to: &mut impl Write,
) -> io::Result<()> {
    let there = paths(store);
    let now = by_letter(there.iter().map(String::as_str));
    told.retain(|letter, path| {
        now.contains_key(letter) || {
            // An error shows again at the next write.
            let _ = writeln!(to, "gone {path}");
            false
        }
    });
    // In the order they were sent.
    for path in &there {
        let Some((agent, name)) = letter(path) else {
            continue;
        };
        let key = (agent.to_string(), name.to_string());
        if now.get(&key) != Some(path) {
            continue;
        }
        match told.get(&key) {
            Some(was) if was == path => continue,
            Some(was) => writeln!(to, "move {was} {path}")?,
            None => {
                // Read or removed since it was listed: the next look has it.
                let Some((at, text)) = read(&store.mail.join(path)) else {
                    continue;
                };
                writeln!(to, "mail {path} {at} {}", text.len())?;
                to.write_all(&text)?;
            }
        }
        told.insert(key, path.clone());
    }
    Ok(())
}
