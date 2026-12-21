//! The mail as chat rooms: a projection of the store, with no terminal
//! in it. A post is one message; a room is a repository and a topic.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use crate::store::{Message, Store};
use crate::util;

/// One message, once, however many mailboxes hold a copy of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Post {
    pub id: String,
    /// When it was sent, in seconds since the epoch.
    pub at: u64,
    pub from: String,
    /// The address it was sent to: one agent, or a broadcast's (`all`,
    /// `reovim-*`).
    pub to: String,
    pub kind: String,
    /// Empty for talk outside a task.
    pub task: String,
    /// The id of the message it answers; empty when it answers none.
    pub re: String,
    pub refs: String,
    /// The text line by line. The first line is the headline.
    pub text: Vec<String>,
    /// Each mailbox it lies in, and when it was read there (`None`:
    /// not yet).
    pub copies: Vec<(String, Option<u64>)>,
}

impl Post {
    pub fn headline(&self) -> &str {
        self.text.first().map_or("", String::as_str)
    }

    /// How many of its recipients have not read it.
    pub fn unread(&self) -> usize {
        self.copies
            .iter()
            .filter(|(_, read)| read.is_none())
            .count()
    }
}

/// A message file as it was read, with what the file system says of it.
struct Letter {
    message: Message,
    at: u64,
    read_at: Option<u64>,
}

/// Every message of a store, kept up to date by reading only the files
/// that are new since the last look.
#[derive(Default)]
pub struct Mail {
    paths: Vec<PathBuf>,
    letters: HashMap<PathBuf, Letter>,
    /// Oldest first.
    pub posts: Vec<Post>,
}

impl Mail {
    /// Look at the store again. Returns whether anything changed: a
    /// message that was read has moved, so its file is a new one too.
    pub fn refresh(&mut self, store: &Store) -> bool {
        let paths = store.all_paths();
        if paths == self.paths {
            return false;
        }
        for path in &paths {
            if !self.letters.contains_key(path)
                && let Some(message) = store.read(path)
            {
                let letter = Letter {
                    at: util::mtime_secs(path),
                    read_at: message.read_at(),
                    message,
                };
                self.letters.insert(path.clone(), letter);
            }
        }
        let there: HashSet<&PathBuf> = paths.iter().collect();
        self.letters.retain(|path, _| there.contains(path));
        self.posts = posts(paths.iter().filter_map(|path| self.letters.get(path)));
        self.paths = paths;
        true
    }
}

/// Letters in the order of their file names, which is the order they
/// were sent in, as posts: the copies of a broadcast become one.
fn posts<'a>(letters: impl Iterator<Item = &'a Letter>) -> Vec<Post> {
    let mut posts: Vec<Post> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for letter in letters {
        let m = &letter.message;
        let copy = (m.to.clone(), letter.read_at);
        if let Some(&index) = at.get(m.id.as_str()) {
            posts[index].copies.push(copy);
            continue;
        }
        at.insert(&m.id, posts.len());
        posts.push(Post {
            id: m.id.clone(),
            at: letter.at,
            from: m.from.clone(),
            to: m.addr.clone(),
            kind: m.kind.clone(),
            task: m.task.clone(),
            re: m.re.clone(),
            refs: m.header("X-Owl-Refs").to_string(),
            // A terminal draws no tab: it stands for the indent it makes.
            text: m
                .body()
                .trim_end()
                .lines()
                .map(|line| line.replace('\t', "    "))
                .collect(),
            copies: vec![copy],
        });
    }
    posts
}

/// What a record says of an agent that places it in a repository.
pub struct Agent {
    pub name: String,
    /// Empty when it has none.
    pub lead: String,
    /// The repository of its own folder: `None` when the folder is in
    /// none, or is gone.
    pub own: Option<String>,
}

/// Each agent's repository: its own folder's, else its lead's, else the
/// one most of the agents it leads have. A lead often sits outside the
/// repository its workers are in, and a stopped worker's worktree is
/// often gone; between them they still name it. An agent that nothing
/// places is left out.
pub fn repos(agents: &[Agent]) -> HashMap<String, String> {
    let mut known: HashMap<String, String> = agents
        .iter()
        .filter_map(|a| Some((a.name.clone(), a.own.clone()?)))
        .collect();
    loop {
        let mut found = Vec::new();
        for agent in agents.iter().filter(|a| !known.contains_key(&a.name)) {
            if let Some(repo) = known.get(&agent.lead) {
                found.push((agent.name.clone(), repo.clone()));
                continue;
            }
            let mut led: BTreeMap<&str, usize> = BTreeMap::new();
            for worker in agents.iter().filter(|w| w.lead == agent.name) {
                if let Some(repo) = known.get(&worker.name) {
                    *led.entry(repo).or_default() += 1;
                }
            }
            // The first name wins a tie, so the answer does not change
            // from one look to the next.
            let most = led.values().copied().max();
            if let Some((repo, _)) = led.iter().find(|(_, count)| Some(**count) == most) {
                found.push((agent.name.clone(), repo.to_string()));
            }
        }
        if found.is_empty() {
            return known;
        }
        known.extend(found);
    }
}

/// A chat room: the posts of one topic in one repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    /// Empty when no repository is known for its posts.
    pub repo: String,
    /// The task its posts are about; empty for the talk outside any.
    pub topic: String,
    /// Where its posts are in the list of all posts, oldest first.
    pub posts: Vec<usize>,
    /// Copies nobody has read yet.
    pub unread: usize,
    /// When its newest post was sent.
    pub last: u64,
}

impl Room {
    /// The topic as it is shown.
    pub fn title(&self) -> &str {
        if self.topic.is_empty() {
            "general"
        } else {
            &self.topic
        }
    }

    /// Everyone who wrote in the room or was written to, in the order
    /// they first appear. `owl` signs the watchdog's notices and is no
    /// agent.
    pub fn people(&self, posts: &[Post]) -> Vec<String> {
        let mut people: Vec<String> = Vec::new();
        for post in self.posts.iter().filter_map(|index| posts.get(*index)) {
            let to = post.copies.iter().map(|(mailbox, _)| mailbox);
            for name in std::iter::once(&post.from).chain(to) {
                if name != "owl" && !people.contains(name) {
                    people.push(name.clone());
                }
            }
        }
        people
    }
}

/// The posts as rooms. A post belongs to the repository of its sender,
/// or of its first recipient when the sender has none (a human's own
/// agent, the watchdog). Repositories come in the order of their newest
/// post, newest first, and so do the rooms of each.
pub fn rooms(posts: &[Post], repo_of: &HashMap<String, String>) -> Vec<Room> {
    let mut rooms: Vec<Room> = Vec::new();
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    for (index, post) in posts.iter().enumerate() {
        let first = post.copies.first().map(|(mailbox, _)| mailbox);
        let repo = repo_of
            .get(&post.from)
            .or_else(|| first.and_then(|mailbox| repo_of.get(mailbox)))
            .cloned()
            .unwrap_or_default();
        let key = (repo, post.task.clone());
        let room = *at.entry(key.clone()).or_insert_with(|| {
            rooms.push(Room {
                repo: key.0,
                topic: key.1,
                posts: Vec::new(),
                unread: 0,
                last: 0,
            });
            rooms.len() - 1
        });
        let room = &mut rooms[room];
        room.posts.push(index);
        room.unread += post.unread();
        room.last = room.last.max(post.at);
    }
    let mut newest: HashMap<String, u64> = HashMap::new();
    for room in &rooms {
        let last = newest.entry(room.repo.clone()).or_default();
        *last = (*last).max(room.last);
    }
    // Newest first; names settle what the clock leaves equal.
    rooms.sort_by(|a, b| {
        (newest[&b.repo], &a.repo, b.last, &a.topic).cmp(&(
            newest[&a.repo],
            &b.repo,
            a.last,
            &b.topic,
        ))
    });
    rooms
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn post(at: u64, from: &str, to: &str, task: &str, read: bool) -> Post {
        Post {
            id: format!("{at:08}-0000-4000-8000-000000000000"),
            at,
            from: from.into(),
            to: to.into(),
            kind: "note".into(),
            task: task.into(),
            re: String::new(),
            refs: String::new(),
            text: vec![format!("post {at}")],
            copies: vec![(to.into(), read.then_some(at + 1))],
        }
    }

    fn agent(name: &str, lead: &str, own: Option<&str>) -> Agent {
        Agent {
            name: name.into(),
            lead: lead.into(),
            own: own.map(String::from),
        }
    }

    #[test]
    fn an_agent_is_placed_by_its_folder_its_lead_or_its_workers() {
        let placed = repos(&[
            // A lead outside any repository: placed by its workers.
            agent("lead", "user", None),
            agent("w1", "lead", Some("reovim")),
            agent("w2", "lead", Some("reovim")),
            agent("w3", "lead", Some("fipe")),
            // A worker whose worktree is gone: placed by its lead.
            agent("gone", "lead", None),
            // Its own agent, in turn, by the worker.
            agent("sub", "gone", None),
            agent("user", "", None),
        ]);
        for name in ["lead", "w1", "gone", "sub"] {
            assert_eq!(
                placed.get(name).map(String::as_str),
                Some("reovim"),
                "{name}"
            );
        }
        assert_eq!(placed["w3"], "fipe");
        // Nothing places the human's agent: it leads `lead`, which is
        // placed, so it is taken for one of that repository's.
        assert_eq!(placed["user"], "reovim");
        assert!(repos(&[agent("alone", "", None)]).is_empty());
    }

    #[test]
    fn a_room_is_a_repository_and_a_topic() {
        let repo_of: HashMap<String, String> =
            [("lead", "reovim"), ("w1", "reovim"), ("f1", "fipe")]
                .map(|(agent, repo)| (agent.to_string(), repo.to_string()))
                .into();
        let posts = vec![
            post(10, "lead", "w1", "ux58", true),
            post(20, "w1", "lead", "ux58", false),
            post(30, "f1", "f1", "e033", true),
            // A human's agent has no repository: the recipient's it is.
            post(40, "user", "lead", "", false),
            post(50, "nobody", "nowhere", "", true),
        ];
        let rooms = rooms(&posts, &repo_of);
        let shown: Vec<(&str, &str, usize, usize)> = rooms
            .iter()
            .map(|r| (r.repo.as_str(), r.title(), r.posts.len(), r.unread))
            .collect();
        // The repository with the newest post first, and in it the room
        // with the newest post.
        assert_eq!(
            shown,
            [
                ("", "general", 1, 0),
                ("reovim", "general", 1, 1),
                ("reovim", "ux58", 2, 1),
                ("fipe", "e033", 1, 0),
            ]
        );
        assert_eq!(rooms[2].people(&posts), ["lead", "w1"]);
        assert_eq!(rooms[2].last, 20);
    }

    #[test]
    fn a_broadcast_is_one_post_with_a_copy_in_each_mailbox() {
        let root = std::env::temp_dir().join(format!("owl-view-{}", util::uuid().unwrap()));
        let store = Store::at(&root);
        for name in ["lead", "w1", "w2"] {
            store.put(name, &[]).unwrap();
        }
        let message = crate::store::Outgoing {
            from: "lead",
            to: "w*",
            kind: crate::store::Kind::Rebase,
            re: "",
            task: "ux58",
            refs: "file:a.rs:4",
            body: "Master moved.\n\nRebase onto abc123.",
        };
        let id = store.cast(&message, &["w1", "w2"]).unwrap();
        let mut mail = Mail::default();
        assert!(mail.refresh(&store) && !mail.refresh(&store));
        let post = &mail.posts[0];
        assert_eq!(mail.posts.len(), 1);
        assert_eq!(
            (post.id.as_str(), post.to.as_str(), post.unread()),
            (id.as_str(), "w*", 2)
        );
        assert_eq!(post.text, ["Master moved.", "", "Rebase onto abc123."]);
        assert_eq!(
            (post.kind.as_str(), post.refs.as_str()),
            ("rebase", "file:a.rs:4")
        );

        // One of the two reads it: the same post, one copy read.
        store.mark_read(&store.unread("w1")[0]).unwrap();
        assert!(mail.refresh(&store));
        let post = &mail.posts[0];
        assert_eq!((mail.posts.len(), post.unread()), (1, 1));
        assert!(
            post.copies
                .iter()
                .any(|(mailbox, read)| mailbox == "w1" && read.is_some())
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
