//! The viewer: the mail as chat rooms, for a human to read. A room is a
//! repository and a topic; `owl view` shows them in a terminal and keeps
//! them up to date. It only reads: no message is marked read by it.
//!
//! Everything that draws lives here, behind the `view` feature; the mail
//! works without it.

mod rooms;
mod ui;

use std::collections::{HashMap, HashSet};
use std::io::{self, IsTerminal};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseButton, MouseEventKind,
};
use ratatui::crossterm::execute;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::flag;

use crate::cli::{Args, Ctx, repository};
use crate::error::{Error, Result};
use crate::help::{Command, page};
use crate::store::{self, Store};
use crate::{out, util};
use rooms::{Agent, Mail, Places, Post, Room};
use ui::{Drawn, Edge, Filter, Person, Place, Scene, Sizes};

/// What the mail's front page says about the viewer.
pub const ABOUT: &str = "\
For you
  view               the mail as chat rooms, one per repository and topic

";

const VIEW: Command = Command {
    name: "view",
    usage: "owl view [<remote> | --local]",
    detail: "\
Shows the mail as chat rooms, for you to read along: a room for each
repository and topic, the newest first. A topic is the task a message is
about; mail about none is the repository's `general` room. A post says when
it was sent, who wrote to whom, what kind it is and whether it was read
(✓ read, ● not yet), then its text. Under a broadcast are the agents it
reached, each with its mark.

Answers are a tree below what they answer, folded into one row: how many
there are, how many of them are unread (●2) and what the newest says. What
was said last is at the end, with the talk it belongs to, and that talk is
open unless you fold it. An answer says what it answers when that is in
another room, or gone.

On the left are the rooms and the people of the open one: ● is an agent that
listens now, ○ one that does not, with its unread mail and when it last
listened. Those that are gone (`owl help ls`) come last. Below the open room
runs the newest mail, whatever its room.

The numbers of unread mail, at the top, beside a room (●2) and on a folded
row, count messages that somebody who is here has not read, each once. Quiet
mail (`owl help send`) waits for nobody and is in none of them, nor in the
number of an agent. The agents at the top are those who are here.

A quiet room is counted, not listed: one that had no mail for a day, unless
two of its people are here. `a` lists all rooms. `o` lists only the rooms
where two are online, and of their people only these. In the room of a task
one of the two has to be a worker that was started for it, as long as the
store has a record of one. Online is who `owl ls`
lists and has listened within the hour, or is woken by the lanes and was not
found unreachable by the watchdog. Of a remote that has not answered for an hour
nobody is.

It only reads. Nothing is marked read, and no agent is woken.

  ↑ ↓ (k j)          the room above, below
  tab, shift-tab     the next repository, the one before
  o                  only who is online, or as before; a machine with
                     nobody online is named below the list
  a                  the quiet rooms too, or as before
  PgUp PgDn          scroll the open room
  Home End           its start, its end
  f                  unfold all its answers, or fold them
  < >                the left column narrower, wider
  - +                the open room lower, higher
  [ ]                the list of rooms lower, higher
  0                  the panes as they were at first
  q, esc             quit

The mouse does the same: a click on a room opens it, and so does a click on
a line of the latest mail; one on a ▸ row unfolds the answers of that post
alone, one on ▾ folds them; the wheel scrolls the open room, or over the
list goes from room to room. A border between two panes can be dragged.
While owl view runs, the terminal selects text with shift held down.

An agent's repository is the one its folder is in; when that says nothing,
its lead's, or the one the agents below it are in. A message is in the
repository of its sender. When the sender has none, or has agents of several
below it, the message is in that of whom it was sent to; where that is as
open, the first of them by name says where. A time is when the message
arrived, on the local clock as it stood when owl view started.

The rooms of each remote (`owl help remote`) are shown too: its repositories
as `box: atlas`, its agents as `box/bob`. One that does not answer is named at
the top, with since when; its mail as it was then stays. <remote> shows that
one alone, --local only what is on this machine.

Examples:
  owl view
  owl view box",
};

/// `owl view ...`: `argv` starts after the command; the global options,
/// if any, are in it. The viewer reports its own errors and returns the
/// exit code.
pub fn run(argv: &[String]) -> u8 {
    match command(argv) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("owl view: {e}");
            e.code()
        }
    }
}

fn command(argv: &[String]) -> Result<()> {
    if argv.first().is_some_and(|arg| arg == "help")
        || argv
            .iter()
            .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        out!("{}", page(&VIEW));
        return Ok(());
    }
    let args = Args::parse(argv, &[], &["--local"])
        .map_err(|e| Error::Syntax(format!("{e}\nusage: {}", VIEW.usage)))?;
    args.at_most(usize::from(!args.flag("--local")))
        .map_err(|e| Error::Syntax(format!("{e}\nusage: {}", VIEW.usage)))?;
    let store = Ctx::new(&args).store;
    let alone = args.pos.first().map(String::as_str);
    if let Some(name) = alone {
        crate::remote::copies(&store, Some(name))?;
    }
    if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        return Err(Error::Usage(
            "it draws in a terminal. For text, one line a message: `owl log`".into(),
        ));
    }
    let source = |(name, store)| Source {
        name,
        store,
        mail: Mail::default(),
        fresh: true,
    };
    let mut sources = Vec::new();
    if !args.flag("--local") {
        sources.extend(
            crate::remote::follow(&store, alone)?
                .into_iter()
                .map(source),
        );
    }
    if alone.is_none() {
        sources.insert(0, source((String::new(), store)));
    }
    // Told to end, it leaves the terminal as it found it. Told again
    // before it has, it ends at once: it may be stuck on a folder or a
    // terminal that does not answer. A hangup is not caught and ends it
    // as it ends any program: it comes when the terminal is gone, and
    // then there is nothing to put back and no key to wait for.
    // ponytail: a hangup sent by hand leaves a terminal that is still
    // there in raw mode (`reset` puts it right), and a viewer made to
    // ignore hangups waits on a closed terminal for ever. A thread that
    // puts the terminal back and exits, when either matters.
    let ended = Arc::new(AtomicBool::new(false));
    for signal in [SIGTERM, SIGINT] {
        let _ = flag::register_conditional_shutdown(signal, 1, Arc::clone(&ended));
        let _ = flag::register(signal, Arc::clone(&ended));
    }
    // A terminal that is set up half is put back before the error is said.
    let mut terminal = ratatui::try_init().inspect_err(|_| {
        let _ = ratatui::try_restore();
    })?;
    // ratatui's own hook puts the screen back when owl panics; of the
    // mouse it does not know.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableMouseCapture);
        hook(info);
    }));
    // Without the mouse the keys still do everything.
    let _ = execute!(io::stdout(), EnableMouseCapture);
    let watched = watch(&mut terminal, sources, &ended);
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    crate::remote::stop();
    watched
}

/// What local time is ahead of UTC, in seconds, from `date +%z`.
// ponytail: one offset for every message, so times before the last change
// to or from summer time are an hour off. A time zone crate when that
// matters.
fn zone() -> i64 {
    let offset = util::out("date", &["+%z"]).unwrap_or_default();
    let digits = |range| offset.get(range).and_then(|d: &str| d.parse::<i64>().ok());
    match (digits(1..3), digits(3..5)) {
        (Some(hours), Some(minutes)) => {
            let ahead = hours * 3600 + minutes * 60;
            if offset.starts_with('-') {
                -ahead
            } else {
                ahead
            }
        }
        _ => 0,
    }
}

/// Mail that is shown: that of this machine, or the copy of a remote's.
struct Source {
    /// Empty for this machine.
    name: String,
    store: Store,
    mail: Mail,
    /// Whether what it says of its agents is of the last hour: a remote
    /// that is away longer says nothing of now.
    fresh: bool,
}

/// Whether an agent that is here can be reached now: it has listened
/// within the hour, or its lane wakes it and the watchdog has not found
/// that this fails.
fn is_online(source: &Source, name: &str) -> bool {
    let ago = util::now().saturating_sub(source.store.last_beat(name));
    let get = |key| source.store.get(name, key);
    source.fresh && (ago <= 3600 || !get("notify").is_empty() && get("health") != "unreachable")
}

/// The source an agent is in and what it is called there, by what it is
/// called here.
fn home<'a>(sources: &'a [Source], name: &'a str) -> Option<(&'a Source, &'a str)> {
    let (source, bare) = name.split_once('/').unwrap_or(("", name));
    let source = sources.iter().find(|s| s.name == source)?;
    Some((source, bare))
}

/// The agents of a source with what places each in a repository.
/// `folders` remembers what git said of each folder, so it is not asked
/// for every agent and every look.
fn agents(source: &Source, folders: &mut HashMap<String, Option<String>>) -> Vec<Agent> {
    let store = &source.store;
    let here = |name: &str| rooms::name_in(&source.name, name);
    store
        .agents()
        .into_iter()
        .map(|name| {
            let record = store.record(&name);
            let cwd = store::kv(&record, "cwd").to_string();
            // The folders of a remote are over there, and so was git asked.
            let own = if source.name.is_empty() {
                folders
                    .entry(cwd)
                    .or_insert_with_key(|cwd| repository(cwd))
                    .clone()
            } else {
                Some(store::kv(&record, "repo").to_string()).filter(|repo| !repo.is_empty())
            };
            Agent {
                lead: here(store::kv(&record, "lead")),
                task: store::kv(&record, "task").to_string(),
                name: here(&name),
                own,
            }
        })
        .collect()
}

/// The people of a room as their stores know them now, those who are
/// `here` first. A name on a message is whatever its file says, so only an
/// agent of a store is looked up.
fn people(
    sources: &[Source],
    room: &Room,
    posts: &[Post],
    known: &[Agent],
    here: &HashSet<String>,
) -> Vec<Person> {
    let mut names = room.people(posts);
    names.sort_by_key(|name| !here.contains(name));
    names
        .into_iter()
        .map(|name| {
            let unread = posts
                .iter()
                .filter(|post| !post.quiet)
                .flat_map(|post| &post.copies)
                .filter(|(mailbox, read)| *mailbox == name && read.is_none())
                .count();
            let agent = known.iter().any(|agent| agent.name == name);
            let Some((source, bare)) = home(sources, &name).filter(|_| agent) else {
                return Person {
                    name,
                    listening: false,
                    seen: None,
                    unread,
                    gone: "unknown".into(),
                };
            };
            let store = &source.store;
            let state = store.get(bare, "state");
            Person {
                listening: store.listening(bare),
                seen: Some(store.last_beat(bare)).filter(|beat| *beat > 0),
                unread,
                gone: Some(state)
                    .filter(|state| matches!(state.as_str(), "stopped" | "failed"))
                    .unwrap_or_default(),
                name,
            }
        })
        .collect()
}

/// The store with `$HOME` written as `~`.
fn short(path: &Path) -> String {
    let home = util::home();
    match path.strip_prefix(&home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// The remotes that do not answer, each with since when.
fn away(sources: &[Source]) -> String {
    let remotes = sources.iter().filter(|source| !source.name.is_empty());
    remotes
        .filter_map(|source| Some((&source.name, crate::remote::away(&source.store)?)))
        .map(|(name, ago)| format!("  {name} away {}", util::age(ago)))
        .collect()
}

/// For each source that has rooms but none that is online: that it is so,
/// and when somebody there was last heard. Its rooms would be missing from
/// the list without a word otherwise.
fn nobody(
    sources: &[Source],
    posts: &[Post],
    rooms: &[Room],
    lists: &[(bool, bool)],
    online: &HashSet<String>,
) -> Vec<String> {
    let mut notes = Vec::new();
    for source in sources {
        let of = |room: &Room| {
            let first = room.posts.first().and_then(|post| posts.get(*post));
            first.is_some_and(|post| post.source == source.name)
        };
        let mut its = rooms.iter().zip(lists).filter(|(room, _)| of(room));
        let mut listed = its.clone().map(|(_, (_, online))| *online);
        if its.next().is_none() || listed.any(|online| online) {
            continue;
        }
        let who = match source.name.as_str() {
            "" if sources.len() == 1 => String::new(),
            "" => "this machine: ".into(),
            name => format!("{name}: "),
        };
        let agents = source.store.agents();
        let beats = agents.iter().map(|name| source.store.last_beat(name));
        let here = |name: &String| online.contains(&rooms::name_in(&source.name, name));
        notes.push(if agents.iter().any(here) {
            format!("{who}no room online")
        } else {
            match beats.max().filter(|beat| *beat > 0) {
                Some(beat) => {
                    let ago = util::age(util::now().saturating_sub(beat));
                    format!("{who}nobody online, last heard {ago} ago")
                }
                None => format!("{who}nobody online"),
            }
        });
    }
    notes
}

fn watch(
    terminal: &mut DefaultTerminal,
    mut sources: Vec<Source>,
    ended: &AtomicBool,
) -> Result<()> {
    let zone = zone();
    let mut posts: Vec<Post> = Vec::new();
    let mut folders = HashMap::new();
    let (mut known, mut rooms): (Vec<Agent>, Vec<Room>) = (Vec::new(), Vec::new());
    // Who is here, as `owl ls` has it, and who of them is online: one that
    // never listened is not. Then for each room whether each filter lists
    // it: `Recent`, `Online`.
    let (mut here, mut online) = (HashSet::new(), HashSet::new());
    let mut lists: Vec<(bool, bool)> = Vec::new();
    let mut filter = Filter::default();
    let mut shown: Vec<usize> = Vec::new();
    let (mut looked, mut looks) = (None::<Instant>, 0u64);
    // The open room, by what it is: the list moves as mail comes in.
    let mut open: Option<(String, String)> = None;
    let (mut at, mut scroll, mut drawn) = (0usize, 0usize, Drawn::default());
    // The threads that were opened or folded, by the id of their first
    // post.
    let mut opened: HashMap<String, bool> = HashMap::new();
    // The first row in sight, to be kept there: whoever has scrolled up
    // reads on, whatever comes in below or above. At its end a room
    // follows what comes.
    let mut place: Option<Place> = None;
    // The sizes of the panes, and the border the mouse holds: where it
    // took it, and the size there was.
    let mut sizes = Sizes::default();
    let mut held: Option<(Edge, (u16, u16), u16)> = None;
    // Whether the screen is behind what there is to show. It is painted
    // only then: a frame costs as much as the open room is long.
    let mut stale = true;
    while !ended.load(Ordering::Relaxed) {
        if looked.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            looked = Some(Instant::now());
            // A folder may become a repository while owl view runs.
            if looks % 60 == 0 {
                folders.clear();
            }
            looks += 1;
            // The agents are read each time: a new one's first message
            // must land in its repository's room, and a record that
            // changes moves its agent.
            let (mut agents_now, mut came) = (Vec::new(), false);
            for source in &mut sources {
                agents_now.extend(agents(source, &mut folders));
                came |= source.mail.refresh(&source.store);
                source.fresh = source.name.is_empty()
                    || crate::remote::away(&source.store).is_none_or(|ago| ago <= 3600);
            }
            if came || agents_now != known {
                known = agents_now;
                let mail = |s| -> (&str, &[Post]) {
                    let s: &Source = s;
                    (&s.name, &s.mail.posts)
                };
                posts = rooms::merge(sources.iter().map(mail));
                rooms = rooms::rooms(&posts, &Places::of(&known));
            }
            here = known
                .iter()
                .map(|agent| agent.name.clone())
                .filter(|name| {
                    home(&sources, name)
                        .is_some_and(|(source, name)| !crate::gone(&source.store, name))
                })
                .collect();
            rooms::count(&mut rooms, &posts, &here);
            online = here
                .iter()
                .filter(|name| {
                    home(&sources, name).is_some_and(|(source, name)| is_online(source, name))
                })
                .cloned()
                .collect();
            let now = util::now();
            lists = rooms
                .iter()
                .map(|room| {
                    let recent = !room.quiet(&posts, &known, &here, now);
                    (recent, room.goes_on(&posts, &known, &online))
                })
                .collect();
            // The clock and the ages have moved on in any case.
            stale = true;
        }
        if stale {
            stale = false;
            let key = |room: &Room| (room.repo.clone(), room.topic.clone());
            let found = open
                .as_ref()
                .and_then(|open| rooms.iter().position(|room| key(room) == *open));
            at = match found {
                Some(at) => at,
                // Nothing was opened yet, or the open room is no more: the
                // newest it is, from its latest post, and it stays open
                // when another room gets newer mail.
                None => {
                    open = rooms.first().map(key);
                    scroll = 0;
                    0
                }
            };
            // The open room is listed in any case.
            let belongs = |index: &usize| {
                let (recent, online) = lists[*index];
                match filter {
                    Filter::Recent => recent,
                    Filter::Online => online,
                    Filter::All => true,
                }
            };
            let listed = (0..rooms.len()).filter(belongs).count();
            shown = (0..rooms.len())
                .filter(|index| *index == at || belongs(index))
                .collect();
            // The talk that goes on is open. It stays so when another one
            // gets newer mail: nothing folds while it is read.
            let threads = rooms.get(at).map(|room| room.threads(&posts));
            if let Some(newest) = threads.as_ref().and_then(|threads| threads.last()) {
                let id = &posts[newest[0].0].id;
                opened.entry(id.clone()).or_insert(true);
            }
            let mut people = rooms
                .get(at)
                .map(|room| people(&sources, room, &posts, &known, &here))
                .unwrap_or_default();
            if filter == Filter::Online {
                people.retain(|person| online.contains(&person.name));
            }
            let notes = match filter {
                Filter::Online => nobody(&sources, &posts, &rooms, &lists, &online),
                _ => Vec::new(),
            };
            let scene = Scene {
                notes: &notes,
                store: sources
                    .first()
                    .map_or(String::new(), |source| match source.name.as_str() {
                        "" => short(&source.store.mail),
                        name => format!("remote {name}"),
                    }),
                away: away(&sources),
                here: &here,
                posts: &posts,
                rooms: &rooms,
                shown: &shown,
                listed,
                filter,
                open: at,
                people: &people,
                opened: &opened,
                scroll,
                place: place.as_ref(),
                sizes,
                now: util::now(),
                zone,
            };
            terminal.draw(|frame| drawn = ui::draw(frame, &scene))?;
            scroll = drawn.scroll;
            place = drawn.place.clone().filter(|_| scroll > 0);
        }

        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        // The first room of the repository `step` away from the open one.
        let repository = |step: isize| {
            let mut firsts: Vec<usize> = Vec::new();
            for index in &shown {
                let above = firsts.last().map(|first| &rooms[*first].repo);
                if above != Some(&rooms[*index].repo) {
                    firsts.push(*index);
                }
            }
            let here = firsts.iter().rposition(|first| *first <= at).unwrap_or(0);
            let there = (here as isize + step).rem_euclid(firsts.len().max(1) as isize);
            firsts.get(there as usize).copied().unwrap_or(0)
        };
        let row = shown.iter().position(|index| *index == at).unwrap_or(0);
        let above = shown.get(row.saturating_sub(1)).copied().unwrap_or(at);
        let below = shown.get(row + 1).copied().unwrap_or(at);
        let mut resize = |edge: Edge, from: u16, by: i16| {
            sizes[edge as usize] = Some(from.saturating_add_signed(by));
            None
        };
        let mut push = |edge: Edge, by: i16| resize(edge, drawn.sizes[edge as usize], by);
        let to = match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                // The terminal is in raw mode, so Ctrl-C arrives as a key.
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return Ok(());
                }
                KeyCode::Up | KeyCode::Char('k') => Some(above),
                KeyCode::Down | KeyCode::Char('j') => Some(below),
                KeyCode::Tab => Some(repository(1)),
                KeyCode::BackTab => Some(repository(-1)),
                KeyCode::PageUp => {
                    scroll = (scroll + drawn.page.max(2) - 1).min(drawn.most);
                    None
                }
                KeyCode::PageDown => {
                    scroll = scroll.saturating_sub(drawn.page.max(2) - 1);
                    None
                }
                KeyCode::Home => {
                    scroll = drawn.most;
                    None
                }
                KeyCode::End => {
                    scroll = 0;
                    None
                }
                KeyCode::Char(key @ ('a' | 'o')) => {
                    let other = if key == 'a' {
                        Filter::All
                    } else {
                        Filter::Online
                    };
                    filter = if filter == other {
                        Filter::Recent
                    } else {
                        other
                    };
                    None
                }
                // All threads of the room; one of them is for the mouse.
                KeyCode::Char('f') => {
                    let threads = rooms.get(at).map(|room| room.threads(&posts));
                    let ids: Vec<&String> = threads
                        .iter()
                        .flatten()
                        .filter(|thread| thread.len() > 1)
                        .map(|thread| &posts[thread[0].0].id)
                        .collect();
                    let open = ids.iter().any(|id| opened.get(*id) != Some(&true));
                    opened.extend(ids.into_iter().map(|id| (id.clone(), open)));
                    None
                }
                KeyCode::Char('<') => push(Edge::Side, -2),
                KeyCode::Char('>') => push(Edge::Side, 2),
                KeyCode::Char('-') => push(Edge::Latest, 1),
                // `+` without its shift.
                KeyCode::Char('+' | '=') => push(Edge::Latest, -1),
                KeyCode::Char('[') => push(Edge::People, 1),
                KeyCode::Char(']') => push(Edge::People, -1),
                KeyCode::Char('0') => {
                    sizes = Sizes::default();
                    None
                }
                _ => continue,
            },
            Event::Mouse(mouse) => {
                let over_rooms = drawn.in_rooms(mouse.column, mouse.row);
                match mouse.kind {
                    MouseEventKind::Drag(MouseButton::Left) => {
                        let Some((edge, at, size)) = held else {
                            continue;
                        };
                        let by = match edge {
                            Edge::Side => i32::from(mouse.column) - i32::from(at.0),
                            Edge::People | Edge::Latest => i32::from(at.1) - i32::from(mouse.row),
                        };
                        resize(edge, size, by as i16)
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        held = drawn.edge_at(mouse.column, mouse.row).map(|edge| {
                            let size = drawn.sizes[edge as usize];
                            (edge, (mouse.column, mouse.row), size)
                        });
                        if let Some(first) = drawn.thread_at(mouse.column, mouse.row) {
                            let open = opened.entry(posts[first].id.clone()).or_default();
                            *open = !*open;
                            place = drawn.place.clone();
                        }
                        drawn.room_at(mouse.column, mouse.row)
                    }
                    MouseEventKind::ScrollUp if over_rooms => Some(above),
                    MouseEventKind::ScrollDown if over_rooms => Some(below),
                    MouseEventKind::ScrollUp => {
                        scroll = (scroll + 3).min(drawn.most);
                        None
                    }
                    MouseEventKind::ScrollDown => {
                        scroll = scroll.saturating_sub(3);
                        None
                    }
                    // A mouse that only moves reports each cell it
                    // crosses, and changes nothing.
                    _ => continue,
                }
            }
            Event::Resize(..) => None,
            _ => continue,
        };
        stale = true;
        if scroll != drawn.scroll {
            place = None;
        }
        if let Some(room) = to.and_then(|to| rooms.get(to)) {
            // A room opens at its latest post.
            if open.as_ref() != Some(&(room.repo.clone(), room.topic.clone())) {
                (scroll, place) = (0, None);
            }
            open = Some((room.repo.clone(), room.topic.clone()));
        }
    }
    Ok(())
}
