//! The mail as chat rooms: a projection of the store, with no terminal
//! in it. A post is one message; a room is a repository and a topic.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use crate::store::{Message, Store};
use crate::util;

/// One message, once, however many mailboxes hold a copy of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Post {
    /// The remote it came from; empty for the mail of this machine.
    pub source: String,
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
    /// It asks for nothing and woke nobody.
    pub quiet: bool,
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

    /// Whether it waits to be read: it is not quiet, and somebody who is
    /// `here` has not read it. Who is gone will not.
    pub fn waits(&self, here: &HashSet<String>) -> bool {
        let unread =
            |(mailbox, read): &(String, _)| Option::is_none(read) && here.contains(mailbox);
        !self.quiet && self.copies.iter().any(unread)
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

/// What a message says, without the characters that are not drawn: a
/// file may hold any, and the rows are measured by what is left.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// Letters in the order of their file names, which is the order they
/// were sent in, as posts: the copies of a broadcast become one.
fn posts<'a>(letters: impl Iterator<Item = &'a Letter>) -> Vec<Post> {
    let mut posts: Vec<Post> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for letter in letters {
        let m = &letter.message;
        let copy = (plain(&m.to), letter.read_at);
        if let Some(&index) = at.get(m.id.as_str()) {
            posts[index].copies.push(copy);
            continue;
        }
        at.insert(&m.id, posts.len());
        posts.push(Post {
            source: String::new(),
            id: m.id.clone(),
            at: letter.at,
            from: plain(&m.from),
            to: plain(&m.addr),
            kind: plain(&m.kind),
            task: plain(&m.task),
            re: m.re.clone(),
            refs: plain(m.header("X-Owl-Refs")),
            // A terminal draws no tab: it stands for the indent it makes.
            text: m
                .body()
                .trim_end()
                .lines()
                .map(|line| plain(&line.replace('\t', "    ")))
                .collect(),
            quiet: m.quiet(),
            copies: vec![copy],
        });
    }
    // By mailbox, not by file: a copy that is read has a new file name,
    // and who a post lies with must not change order for that.
    for post in &mut posts {
        post.copies.sort();
    }
    posts
}

/// What an agent is called here: `box/bob` when it is the remote box's.
pub fn name_in(source: &str, name: &str) -> String {
    // Nobody is nobody everywhere, and `owl` signs for every machine.
    if source.is_empty() || name.is_empty() || name == "owl" {
        name.to_string()
    } else {
        format!("{source}/{name}")
    }
}

/// The posts of several sources as one list, oldest first.
pub fn merge<'a>(sources: impl Iterator<Item = (&'a str, &'a [Post])>) -> Vec<Post> {
    let (mut all, mut count): (Vec<Post>, usize) = (Vec::new(), 0);
    for (source, posts) in sources {
        count += 1;
        all.extend(posts.iter().cloned().map(|mut post| {
            post.source = source.to_string();
            post.from = name_in(source, &post.from);
            post.to = name_in(source, &post.to);
            for (mailbox, _) in &mut post.copies {
                *mailbox = name_in(source, mailbox);
            }
            post
        }));
    }
    // Those of one source are in order already, finer than by the second.
    if count > 1 {
        all.sort_by_key(|post| post.at);
    }
    all
}

/// What a record says of an agent that places it in a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub name: String,
    /// Empty when it has none.
    pub lead: String,
    /// The task it was started for; empty when it was for none.
    pub task: String,
    /// The repository of its own folder: `None` when the folder is in
    /// none, or is gone.
    pub own: Option<String>,
}

/// The repository of each agent.
#[derive(Default)]
pub struct Places {
    /// As its own folder says, else its lead's: a stopped worker's
    /// worktree is often gone. Else the one all the agents below it are
    /// in: a lead often sits outside the repository its workers are in.
    sure: HashMap<String, String>,
    /// Those, and for an agent with agents of several repositories below
    /// it (a human's own agent) the one most of them are in: a guess. An
    /// agent that nothing places is in neither.
    any: HashMap<String, String>,
}

/// Agents with no place take their lead's, as far down as leads go.
fn follow(agents: &[Agent], placed: &mut HashMap<String, String>) {
    loop {
        let found: Vec<(String, String)> = agents
            .iter()
            .filter(|agent| !placed.contains_key(&agent.name))
            .filter_map(|agent| Some((agent.name.clone(), placed.get(&agent.lead)?.clone())))
            .collect();
        if found.is_empty() {
            return;
        }
        placed.extend(found);
    }
}

impl Places {
    pub fn of(agents: &[Agent]) -> Places {
        let mut sure: HashMap<String, String> = agents
            .iter()
            .filter_map(|a| Some((a.name.clone(), a.own.clone()?)))
            .collect();
        follow(agents, &mut sure);
        let lead_of: HashMap<&str, &str> = agents
            .iter()
            .map(|a| (a.name.as_str(), a.lead.as_str()))
            .collect();
        // Each agent that is placed counts for everyone above it that is
        // not: for its lead, its lead's lead and so on. One with a single
        // repository below it is placed by that, and so are those who
        // follow it; they count in turn. What is left then is a guess.
        let guessed = loop {
            let mut below: HashMap<&str, BTreeMap<&str, usize>> = HashMap::new();
            for agent in agents {
                let Some(repo) = sure.get(&agent.name) else {
                    continue;
                };
                // Leads may go in a circle: the count ends where it began.
                let mut seen = vec![agent.name.as_str()];
                let mut above = agent.lead.as_str();
                while let Some(next) = lead_of.get(above).filter(|_| !seen.contains(&above)) {
                    if !sure.contains_key(above) {
                        *below.entry(above).or_default().entry(repo).or_default() += 1;
                    }
                    seen.push(above);
                    above = next;
                }
            }
            let (mut agreed, mut guessed) = (Vec::new(), Vec::new());
            for (name, repos) in below {
                // The first name wins a tie, so the answer does not change
                // from one look to the next.
                let most = repos.values().copied().max();
                let Some((repo, _)) = repos.iter().find(|(_, count)| Some(**count) == most) else {
                    continue;
                };
                let place = (name.to_string(), repo.to_string());
                if repos.len() == 1 {
                    agreed.push(place);
                } else {
                    guessed.push(place);
                }
            }
            if agreed.is_empty() {
                break guessed;
            }
            sure.extend(agreed);
            follow(agents, &mut sure);
        };
        let mut any = sure.clone();
        any.extend(guessed);
        follow(agents, &mut any);
        Places { sure, any }
    }

    /// The repository a post belongs to: its sender's, or that of whom it
    /// was sent to. Who is surely in one comes first, so what a human's
    /// own agent writes to a lead is in that lead's repository, and so is
    /// the answer, whatever else the human leads. Where each of them is
    /// placed by a guess at most, the first by name says where: a talk is
    /// in one room, whoever of the two writes. Empty when nobody of the
    /// post has a repository.
    fn of_post(&self, post: &Post) -> &str {
        let ends = || {
            let to = post.copies.iter().map(|(mailbox, _)| mailbox);
            std::iter::once(&post.from).chain(to)
        };
        let guessed = || {
            let mut names: Vec<&String> = ends().collect();
            names.sort();
            names.into_iter().find_map(|name| self.any.get(name))
        };
        ends()
            .find_map(|name| self.sure.get(name))
            .or_else(guessed)
            .map_or("", String::as_str)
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
    /// How many of its posts wait to be read: see `count`.
    pub unread: usize,
    /// When its newest post was sent.
    pub last: u64,
}

/// A post and what was said in answer to it: where each post is in the
/// list of all posts, and how many answers deep it is. The first, at 0,
/// answers none of the room's.
pub type Thread = Vec<(usize, usize)>;

impl Room {
    /// The posts as threads: each answer below what it answers. Of the
    /// threads, and of several answers to one post, the one that has the
    /// newest post in it is the last, so the newest of the room is at its
    /// end, whatever it answers.
    pub fn threads(&self, posts: &[Post]) -> Vec<Thread> {
        let at: HashMap<&str, usize> = self
            .posts
            .iter()
            .map(|index| (posts[*index].id.as_str(), *index))
            .collect();
        let asked = |index: usize| {
            let re = posts[index].re.as_str();
            at.get(re).copied().filter(|_| !re.is_empty())
        };
        let mut answers: HashMap<usize, Vec<usize>> = HashMap::new();
        for index in &self.posts {
            if let Some(asked) = asked(*index) {
                answers.entry(asked).or_default().push(*index);
            }
        }
        // The newest post of each and those below it. From the newest
        // down, each marks what is above it, as far as that is not marked
        // by a newer one.
        let mut newest: HashMap<usize, usize> = HashMap::new();
        for index in self.posts.iter().rev() {
            let mut above = Some(*index);
            while let Some(post) = above.filter(|post| !newest.contains_key(post)) {
                newest.insert(post, *index);
                above = asked(post);
            }
        }
        for answers in answers.values_mut() {
            answers.sort_by_key(|answer| newest[answer]);
        }
        // What answers nothing here begins a thread. Then every post is
        // tried: a file may say anything, and of posts that answer each
        // other in a circle the oldest has to begin one.
        let begin = self.posts.iter().filter(|index| asked(**index).is_none());
        let mut placed: HashSet<usize> = HashSet::new();
        let mut threads: Vec<Thread> = Vec::new();
        for first in begin.chain(&self.posts) {
            let mut thread = Thread::new();
            let mut next = vec![(*first, 0)];
            while let Some((index, depth)) = next.pop() {
                if !placed.insert(index) {
                    continue;
                }
                thread.push((index, depth));
                let below = answers.get(&index).into_iter().flatten().rev();
                next.extend(below.map(|answer| (*answer, depth + 1)));
            }
            if !thread.is_empty() {
                threads.push(thread);
            }
        }
        threads.sort_by_key(|thread| newest[&thread[0].0]);
        threads
    }

    /// The topic as it is shown.
    pub fn title(&self) -> &str {
        if self.topic.is_empty() {
            "general"
        } else {
            &self.topic
        }
    }

    /// Whether nothing goes on in the room: no mail for a day, and not
    /// two of its people are `here` to write to each other.
    pub fn quiet(
        &self,
        posts: &[Post],
        agents: &[Agent],
        here: &HashSet<String>,
        now: u64,
    ) -> bool {
        now.saturating_sub(self.last) > 86_400 && !self.goes_on(posts, agents, here)
    }

    /// Whether two of its people are in `here`. One is not enough: a lead
    /// is in all its rooms. Nor are any two in the room of a task that some
    /// of its people were started for: one of these has to be there, or
    /// nobody is at the task, whoever else once had a line in the room.
    pub fn goes_on(&self, posts: &[Post], agents: &[Agent], here: &HashSet<String>) -> bool {
        let people = self.people(posts);
        if people.iter().filter(|name| here.contains(*name)).count() < 2 {
            return false;
        }
        let mut workers = agents
            .iter()
            .filter(|agent| !self.topic.is_empty() && agent.task == self.topic)
            .filter(|agent| people.contains(&agent.name))
            .peekable();
        workers.peek().is_none() || workers.any(|agent| here.contains(&agent.name))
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

/// Count what waits to be read in each room by who is `here`, which
/// changes without a new post.
pub fn count(rooms: &mut [Room], posts: &[Post], here: &HashSet<String>) {
    for room in rooms {
        let its = room.posts.iter().filter_map(|index| posts.get(*index));
        room.unread = its.filter(|post| post.waits(here)).count();
    }
}

/// The posts as rooms. Repositories come in the order of their newest
/// post, newest first, and so do the rooms of each.
pub fn rooms(posts: &[Post], places: &Places) -> Vec<Room> {
    let mut rooms: Vec<Room> = Vec::new();
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    for (index, post) in posts.iter().enumerate() {
        // Of a remote, also what is in no repository stays its own.
        let repo = match (post.source.as_str(), places.of_post(post)) {
            ("", repo) => repo.to_string(),
            (source, repo) => format!("{source}: {repo}").trim_end().to_string(),
        };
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
            source: String::new(),
            id: format!("{at:08}-0000-4000-8000-000000000000"),
            at,
            from: from.into(),
            to: to.into(),
            kind: "note".into(),
            task: task.into(),
            re: String::new(),
            refs: String::new(),
            text: vec![format!("post {at}")],
            quiet: false,
            copies: vec![(to.into(), read.then_some(at + 1))],
        }
    }

    /// Everybody who has mail.
    pub fn everybody(posts: &[Post]) -> HashSet<String> {
        let copies = posts.iter().flat_map(|post| &post.copies);
        copies.map(|(mailbox, _)| mailbox.clone()).collect()
    }

    /// The rooms, with everybody here.
    pub fn counted(posts: &[Post], places: &Places) -> Vec<Room> {
        let mut rooms = rooms(posts, places);
        count(&mut rooms, posts, &everybody(posts));
        rooms
    }

    pub fn agent(name: &str, lead: &str, own: Option<&str>) -> Agent {
        Agent {
            name: name.into(),
            lead: lead.into(),
            task: String::new(),
            own: own.map(String::from),
        }
    }

    #[test]
    fn the_mail_of_a_remote_has_rooms_and_names_of_its_own() {
        // The same names, the same repository and topic on both machines.
        let here = [
            post(1, "lead", "w1", "ux", true),
            post(4, "x", "y", "", true),
        ];
        let there = [
            post(2, "lead", "w1", "ux", false),
            post(3, "owl", "x", "", true),
        ];
        let all = merge([("", &here[..]), ("box", &there[..])].into_iter());
        let places = Places::of(&[
            agent("w1", "lead", Some("atlas")),
            agent("box/w1", "box/lead", Some("atlas")),
        ]);
        let rooms: Vec<(String, String, Vec<String>)> = rooms(&all, &places)
            .iter()
            .map(|room| (room.repo.clone(), room.topic.clone(), room.people(&all)))
            .collect();
        let room = |repo: &str, topic: &str, people: &[&str]| {
            let people = people.iter().map(|name| name.to_string()).collect();
            (repo.to_string(), topic.to_string(), people)
        };
        assert_eq!(
            rooms,
            [
                room("", "", &["x", "y"]),
                room("box:", "", &["box/x"]),
                room("box: atlas", "ux", &["box/lead", "box/w1"]),
                room("atlas", "ux", &["lead", "w1"]),
            ]
        );
    }

    #[test]
    fn an_agent_is_placed_by_its_folder_its_lead_or_its_workers() {
        let placed = Places::of(&[
            // A lead outside any repository, with workers in two.
            agent("lead", "user", None),
            agent("w1", "lead", Some("reovim")),
            agent("w2", "lead", Some("reovim")),
            agent("w3", "lead", Some("fipe")),
            // A worker whose worktree is gone: placed by its lead.
            agent("gone", "lead", None),
            // Its own agent, in turn, by the worker.
            agent("sub", "gone", None),
            agent("user", "", None),
            // A lead outside the one repository all its workers are in,
            // and workers of its whose worktrees are gone.
            agent("solo", "user", None),
            agent("s1", "solo", Some("atlas")),
            agent("s2", "solo", None),
            agent("s3", "solo", None),
            // One whose lead has a folder is where the lead is.
            agent("w4", "w1", None),
        ]);
        let sure = |name: &str| placed.sure.get(name).map(String::as_str);
        let any = |name: &str| placed.any.get(name).map(String::as_str);
        assert_eq!(
            ["w1", "w3", "w4", "solo", "s1", "s2", "s3"].map(sure),
            [
                "reovim", "fipe", "reovim", "atlas", "atlas", "atlas", "atlas"
            ]
            .map(Some)
        );
        // Where the agents below are in several repositories, most of them
        // say where: a guess, and so is the place of those who follow it.
        for name in ["lead", "gone", "sub"] {
            assert_eq!((sure(name), any(name)), (None, Some("reovim")), "{name}");
        }
        // Nothing else places the human's agent. Who is surely placed
        // below it counts, by a lead as well as by a folder: four in
        // atlas, three in reovim. Those placed by a guess do not.
        assert_eq!((sure("user"), any("user")), (None, Some("atlas")));
        // Nobody below, nobody above, or only each other.
        let nowhere = Places::of(&[
            agent("alone", "", None),
            agent("self", "self", None),
            agent("a", "b", None),
            agent("b", "a", None),
        ]);
        assert!(nowhere.any.is_empty());
        // A circle of leads above a placed agent ends.
        let circle = Places::of(&[
            agent("a", "b", None),
            agent("b", "a", None),
            agent("w", "a", Some("atlas")),
        ]);
        assert_eq!(
            (&circle.sure["a"], &circle.sure["b"]),
            (&"atlas".to_string(), &"atlas".to_string())
        );
    }

    #[test]
    fn a_room_is_a_repository_and_a_topic() {
        let places = Places::of(&[
            agent("lead", "", Some("reovim")),
            agent("w1", "lead", None),
            agent("f1", "", Some("fipe")),
        ]);
        let posts = vec![
            post(10, "lead", "w1", "ux58", true),
            post(20, "w1", "lead", "ux58", false),
            post(30, "f1", "f1", "e033", true),
            // A human's agent has no repository: the recipient's it is.
            post(40, "user", "lead", "", false),
            post(50, "nobody", "nowhere", "", true),
        ];
        let rooms = counted(&posts, &places);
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
    fn a_talk_stays_in_one_room_when_one_side_leads_two_repositories() {
        // The human's agent sits in no repository and leads a lead in
        // each of two; neither lead sits in its repository either. By
        // the agents below it the human would be in `alpha`.
        let places = Places::of(&[
            agent("user", "", None),
            agent("alpha-lead", "user", None),
            agent("alpha-w", "alpha-lead", Some("alpha")),
            agent("beta-lead", "user", None),
            agent("beta-w", "beta-lead", Some("beta")),
        ]);
        let cast = |at, from: &str, to: &str, mailboxes: &[&str]| {
            let mut post = post(at, from, to, "", false);
            post.copies = mailboxes.iter().map(|m| (m.to_string(), None)).collect();
            post
        };
        let posts = vec![
            post(10, "user", "beta-lead", "port", true),
            post(20, "beta-lead", "user", "port", false),
            // A broadcast of the human's is with the first of its
            // mailboxes by name; a lead's is in the lead's repository,
            // whoever else gets it.
            cast(30, "user", "*-lead", &["alpha-lead", "beta-lead"]),
            cast(
                40,
                "beta-lead",
                "all",
                &["alpha-lead", "alpha-w", "beta-w", "user"],
            ),
            // A note to itself is where the guess puts the human.
            post(50, "user", "user", "", true),
        ];
        let shown: Vec<(String, usize)> = rooms(&posts, &places)
            .iter()
            .map(|r| (format!("{} # {}", r.repo, r.title()), r.posts.len()))
            .collect();
        // The question and its answer are both in beta.
        assert_eq!(
            shown,
            [
                ("alpha # general".to_string(), 2),
                ("beta # general".to_string(), 1),
                ("beta # port".to_string(), 2)
            ]
        );
    }

    #[test]
    fn a_talk_stays_in_one_room_when_both_sides_are_guesses() {
        // Both have agents of two repositories below them: by those, ops
        // would be in alpha and the human in beta.
        let places = Places::of(&[
            agent("user", "", None),
            agent("ops", "user", None),
            agent("ops-a", "ops", Some("alpha")),
            agent("ops-b", "ops", Some("beta")),
            agent("b-lead", "user", Some("beta")),
        ]);
        assert_eq!(
            ["ops", "user"].map(|name| places.any[name].as_str()),
            ["alpha", "beta"]
        );
        assert!(!places.sure.contains_key("ops") && !places.sure.contains_key("user"));
        let posts = vec![
            post(10, "user", "ops", "t", true),
            post(20, "ops", "user", "t", false),
        ];
        let shown: Vec<(String, usize)> = rooms(&posts, &places)
            .iter()
            .map(|r| (format!("{} # {}", r.repo, r.title()), r.posts.len()))
            .collect();
        assert_eq!(shown, [("alpha # t".to_string(), 2)]);
    }

    #[test]
    fn a_room_is_quiet_after_a_day_unless_two_are_there_to_talk() {
        let posts = vec![post(1000, "lead", "w1", "t", true)];
        let room = &rooms(&posts, &Places::default())[0];
        let quiet = |here: &[&str], now| {
            let here = here.iter().map(|name| name.to_string()).collect();
            room.quiet(&posts, &[], &here, now)
        };
        let day = 86_400;
        // A lead is there for all its rooms, so one alone does not count,
        // nor does an agent of another room.
        assert!(!quiet(&[], 1000 + day) && quiet(&[], 1001 + day));
        assert!(quiet(&["lead", "w2"], 1001 + day));
        assert!(!quiet(&["lead", "w1"], 1001 + day));
    }

    #[test]
    fn a_message_waits_once_for_who_is_here_and_not_when_it_is_quiet() {
        let mut posts = vec![
            post(1, "lead", "w*", "", false),
            post(2, "w1", "lead", "", false),
        ];
        posts[0].copies = ["w1", "w2", "w3"].map(|name| (name.into(), None)).into();
        let waiting = |posts: &[Post], here: &[&str]| {
            let here = here.iter().map(|name| name.to_string()).collect();
            let mut rooms = rooms(posts, &Places::default());
            count(&mut rooms, posts, &here);
            rooms[0].unread
        };
        assert_eq!(waiting(&posts, &["lead", "w1", "w2", "w3"]), 2);
        assert_eq!(waiting(&posts, &["w3"]), 1);
        assert_eq!(waiting(&posts, &[]), 0);
        posts[0].copies[2].1 = Some(3);
        assert_eq!(waiting(&posts, &["w3"]), 0);
        posts[1].quiet = true;
        assert_eq!(waiting(&posts, &["lead", "w1"]), 1);
    }

    #[test]
    fn at_a_task_goes_on_what_one_of_its_workers_is_there_for() {
        let posts = [
            post(1, "lead", "w1", "login", true),
            post(2, "lead", "w2", "login", true),
            post(3, "lead", "w2", "", true),
        ];
        let worker = |name: &str, task: &str| Agent {
            task: task.into(),
            ..agent(name, "lead", None)
        };
        let agents = [
            worker("w1", "login"),
            worker("w2", "port"),
            worker("w3", "login"),
        ];
        let rooms = rooms(&posts, &Places::default());
        let on = |topic: &str, agents: &[Agent], here: &[&str]| {
            let here = here.iter().map(|name| name.to_string()).collect();
            let room = rooms.iter().find(|room| room.topic == topic).unwrap();
            room.goes_on(&posts, agents, &here)
        };
        // w2 had a line in the room of w1's task; w3 never was in it.
        assert!(on("login", &agents, &["lead", "w1"]));
        assert!(!on("login", &agents, &["lead", "w2", "w3"]));
        assert!(!on("login", &agents, &["w1"]));
        // A topic nobody was started for, and the talk outside any.
        assert!(on("login", &agents[1..2], &["lead", "w2"]));
        assert!(on("", &agents, &["lead", "w2"]));
    }

    #[test]
    fn an_answer_is_below_what_it_answers() {
        // Each post by its time, and the time of the one it answers.
        let threads = |posts: &[(u64, u64)]| -> Vec<Vec<(u64, usize)>> {
            let posts: Vec<Post> = posts
                .iter()
                .map(|(at, re)| {
                    let mut post = post(*at, "a", "b", "t", true);
                    if *re > 0 {
                        post.re = self::post(*re, "a", "b", "t", true).id;
                    }
                    post
                })
                .collect();
            let room = &rooms(&posts, &Places::default())[0];
            let threads = room.threads(&posts).into_iter();
            threads
                .map(|t| {
                    t.into_iter()
                        .map(|(i, depth)| (posts[i].at, depth))
                        .collect()
                })
                .collect()
        };
        // Two answers to 10, the older of them answered in turn: with the
        // newest post it is the last of the two, and their thread is the
        // last of the room, though 20 began later. 40 answers a message
        // the room does not have.
        assert_eq!(
            threads(&[(10, 0), (20, 0), (30, 10), (40, 99), (50, 10), (60, 30)]),
            [
                vec![(20, 0)],
                vec![(40, 0)],
                vec![(10, 0), (50, 1), (30, 1), (60, 2)],
            ]
        );
        // Posts that answer themselves or each other are still shown, once.
        assert_eq!(
            threads(&[(10, 10), (20, 30), (30, 20)]),
            [vec![(10, 0)], vec![(20, 0), (30, 1)]]
        );
        // No chain is too long to follow.
        let chain: Vec<(u64, u64)> = (1..=50_000).map(|at| (at, at - 1)).collect();
        assert_eq!(threads(&chain)[0].last(), Some(&(50_000, 49_999)));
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
            quiet: false,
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
        // The copies stay in the order of their mailboxes, read or not.
        let read: Vec<(&str, bool)> = post
            .copies
            .iter()
            .map(|(mailbox, read)| (mailbox.as_str(), read.is_some()))
            .collect();
        assert_eq!(read, [("w1", true), ("w2", false)]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
