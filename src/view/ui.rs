//! Painting the rooms: a header, the rooms and the people of the open one
//! on the left, its posts over the newest mail of all rooms on the right,
//! and a row of keys.

use ratatui::Frame;
use ratatui::buffer::CellWidth;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line as Row, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_segmentation::UnicodeSegmentation;

use std::collections::{HashMap, HashSet};

use super::rooms::{Post, Room, Thread};
use crate::util;

/// What a clock takes at the start of a post's first row; the rows below
/// it are indented as far.
const INDENT: usize = 6;

/// What an answer is indented by, below what it answers.
const STEP: usize = 3;

/// A border between two panes, by the size it changes when it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The width of the rooms and the people.
    Side,
    /// The height of the people, under the rooms.
    People,
    /// The height of the latest mail, under the open room.
    Latest,
}

/// A row of a room by what it shows: the id of a post, and which of the
/// post's rows it is.
pub type Place = (String, usize);

/// The size at each `Edge` as the reader chose it; `None` is what the
/// terminal's own size gives.
pub type Sizes = [Option<u16>; 3];

/// Which rooms are listed.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Filter {
    /// Those where something goes on: see `Room::quiet`.
    #[default]
    Recent,
    /// Those where two are online, and of their people only these.
    Online,
    All,
}

/// One of the open room's people, as the store knows it now.
pub struct Person {
    pub name: String,
    /// Its own watch or wait is running.
    pub listening: bool,
    /// When it last listened; `None` when it never did.
    pub seen: Option<u64>,
    /// Mail in its mailbox that it has not read, from any room.
    pub unread: usize,
    /// Why it will not listen: `stopped` or `failed` for a lane that is
    /// gone, `unknown` for a name the store has no agent for. Empty
    /// otherwise.
    pub gone: String,
}

/// Everything one frame shows.
pub struct Scene<'a> {
    /// Where the mail is.
    pub store: String,
    /// What there is to say of the remotes that do not answer.
    pub away: String,
    /// Who is here, as `owl ls` has it.
    pub here: &'a HashSet<String>,
    pub posts: &'a [Post],
    pub rooms: &'a [Room],
    /// Those that are listed, by their place in `rooms`. The others are
    /// quiet.
    pub shown: &'a [usize],
    /// How many belong there by the filter: the open one is listed in any
    /// case, and is not counted for that.
    pub listed: usize,
    pub filter: Filter,
    /// Said below the list: why rooms are missing from it.
    pub notes: &'a [String],
    /// The room that is open: its place in `rooms`.
    pub open: usize,
    pub people: &'a [Person],
    /// The threads whose answers are shown, by the id of their first
    /// post. One that is not here is folded.
    pub opened: &'a HashMap<String, bool>,
    /// Rows scrolled up from the end of the open room.
    pub scroll: usize,
    /// What is to be the first row in sight, whatever `scroll` says: what
    /// is read stays where it is when the rows around it change.
    pub place: Option<&'a Place>,
    pub sizes: Sizes,
    /// Seconds since the epoch.
    pub now: u64,
    /// What local time is ahead of UTC, in seconds.
    pub zone: i64,
}

/// What the frame turned out to be, for the keys that scroll and for the
/// mouse.
#[derive(Clone, Default)]
pub struct Drawn {
    /// The rows of the open room that fit.
    pub page: usize,
    /// How far up it can be scrolled.
    pub most: usize,
    /// How far up it is.
    pub scroll: usize,
    /// The first row in sight.
    pub place: Option<Place>,
    /// Where the list of rooms is on the screen, and the room each of its
    /// rows stands for (`None`: the name of a repository).
    rooms: (Rect, Vec<Option<usize>>),
    /// The same for the newest mail of all rooms.
    latest: (Rect, Vec<Option<usize>>),
    /// Where the open room is, and for each of its rows that folds a
    /// thread the first post of that.
    threads: (Rect, Vec<Option<usize>>),
    /// The size at each `Edge`.
    pub sizes: [u16; 3],
    /// The panes with their borders: the rooms, the people, the open room
    /// and the latest mail.
    panes: [Rect; 4],
}

/// What the row at a place on the screen stands for in a list.
fn hit((area, rows): &(Rect, Vec<Option<usize>>), column: u16, row: u16) -> Option<usize> {
    if !area.contains(Position::new(column, row)) {
        return None;
    }
    *rows.get(usize::from(row - area.y))?
}

impl Drawn {
    /// The room shown at a place on the screen: a row of the list of
    /// rooms, or a line of the latest mail.
    pub fn room_at(&self, column: u16, row: u16) -> Option<usize> {
        hit(&self.rooms, column, row).or_else(|| hit(&self.latest, column, row))
    }

    /// The thread that a click there folds or unfolds: the place of its
    /// first post in the list of all posts.
    pub fn thread_at(&self, column: u16, row: u16) -> Option<usize> {
        hit(&self.threads, column, row)
    }

    /// The border at a place on the screen. Each is two cells thick: one
    /// of either pane.
    pub fn edge_at(&self, column: u16, row: u16) -> Option<Edge> {
        let [rooms, people, open, latest] = self.panes;
        let at = Position::new(column, row);
        let between = |upper: Rect, lower: Rect| {
            (upper.contains(at) && row + 1 == lower.y) || (lower.contains(at) && row == lower.y)
        };
        let sides = [rooms, people, open, latest];
        if !sides.iter().any(|pane| pane.contains(at)) {
            None
        } else if column + 1 == open.x || column == open.x {
            Some(Edge::Side)
        } else if between(rooms, people) {
            Some(Edge::People)
        } else if between(open, latest) {
            Some(Edge::Latest)
        } else {
            None
        }
    }

    /// Whether a place on the screen is in the list of rooms.
    pub fn in_rooms(&self, column: u16, row: u16) -> bool {
        self.rooms.0.contains(Position::new(column, row))
    }
}

fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// The color of a name, the same wherever it stands and whenever owl
/// runs. Twelve hues that read on a dark and on a light terminal.
pub fn hue(name: &str) -> Color {
    const HUES: [u8; 12] = [39, 208, 77, 213, 220, 44, 141, 203, 113, 180, 111, 175];
    // FNV-1a: the standard library's hasher is seeded anew for each run.
    let hash = name.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    Color::Indexed(HUES[hash as usize % HUES.len()])
}

fn kind_style(kind: &str) -> Style {
    match kind {
        "question" => Style::new().fg(Color::Yellow),
        "answer" => Style::new().fg(Color::Green),
        "done" => bold().fg(Color::LightGreen),
        "blocked" => bold().fg(Color::Red),
        "stop" => Style::new().fg(Color::Red),
        "fix" => Style::new().fg(Color::Magenta),
        "rebase" => Style::new().fg(Color::Cyan),
        "note" => Style::new(),
        // The handshake and receipts: said for the protocol's sake.
        _ => dim(),
    }
}

/// `2026-12-21T14:02:11` in local time. A file may claim any time; past
/// the year 9999 the date would no longer be as wide as it is taken for.
fn local(at: u64, zone: i64) -> String {
    util::iso(at.saturating_add_signed(zone).min(253_402_300_799))
}

fn clock(at: u64, zone: i64) -> String {
    local(at, zone)[11..16].to_string()
}

fn day(at: u64, zone: i64) -> String {
    local(at, zone)[..10].to_string()
}

/// How long ago, in at most four cells.
fn ago(secs: u64) -> String {
    match secs / 86_400 {
        days @ 1000.. => format!("{}y", (days / 365).min(999)),
        _ => util::age(secs),
    }
}

/// What the terminal draws of `text`, piece by piece, and the cells each
/// piece takes. ratatui draws a letter and its marks as one, and leaves
/// control characters out; rows are measured the same way here, with its
/// own measure, or they would end past the edge.
fn pieces(text: &str) -> impl DoubleEndedIterator<Item = (&str, usize)> {
    text.graphemes(true)
        .filter(|piece| !piece.contains(char::is_control))
        .map(|piece| (piece, usize::from(piece.cell_width())))
}

fn cells(text: &str) -> usize {
    pieces(text).map(|(_, wide)| wide).sum()
}

/// The start of `text`, in at most `room` cells.
pub fn cut(text: &str, room: usize) -> String {
    let mut used = 0;
    pieces(text)
        .take_while(|(_, wide)| {
            used += wide;
            used <= room
        })
        .map(|(piece, _)| piece)
        .collect()
}

/// `text` cut or padded to exactly `room` cells.
fn fit(text: &str, room: usize) -> String {
    let cut = cut(text, room);
    let pad = room.saturating_sub(cells(&cut));
    cut + &" ".repeat(pad)
}

/// A name in at most `room` cells. One too long loses its start, not its
/// end: the names of one repository begin alike.
fn tail(name: &str, room: usize) -> String {
    if cells(name) <= room {
        return pieces(name).map(|(piece, _)| piece).collect();
    }
    // One cell is the mark of what is left out.
    let mut used = 1;
    let mut kept: Vec<&str> = pieces(name)
        .rev()
        .take_while(|(_, wide)| {
            used += wide;
            used <= room
        })
        .map(|(piece, _)| piece)
        .collect();
    kept.reverse();
    match room {
        0 => String::new(),
        _ => format!("…{}", kept.concat()),
    }
}

/// One line of a message as rows at most `width` cells wide. Words stay
/// whole when they fit, and what the line is indented by stays with its
/// first row: mail quotes code.
pub fn wrap(line: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let lead: String = line
        .chars()
        .take_while(|c| *c == ' ')
        .take(width / 2)
        .collect();
    let mut used = lead.len();
    let mut rows = vec![lead];
    let mut fresh = true;
    for word in line.split_whitespace() {
        let wide = cells(word);
        if !fresh && used + 1 + wide <= width {
            let row = rows.last_mut().expect("there is always a row");
            row.push(' ');
            row.push_str(word);
            used += 1 + wide;
            continue;
        }
        if !fresh {
            rows.push(String::new());
            used = 0;
        }
        fresh = false;
        // A word wider than a row is cut where the row ends.
        for (piece, wide) in pieces(word) {
            if used > 0 && used + wide > width {
                rows.push(String::new());
                used = 0;
            }
            rows.last_mut()
                .expect("there is always a row")
                .push_str(piece);
            used += wide;
        }
    }
    rows
}

/// Whether a post was read: by its one recipient, or by how many of a
/// broadcast's.
fn receipt(post: &Post) -> Span<'static> {
    let (unread, copies) = (post.unread(), post.copies.len());
    match (unread, copies) {
        (0, _) => Span::styled(" ✓", Style::new().fg(Color::Green)),
        (_, 1) => Span::styled(" ●", Style::new().fg(Color::Yellow)),
        _ => Span::styled(
            format!(" ● {}/{copies} read", copies - unread),
            Style::new().fg(Color::Yellow),
        ),
    }
}

/// The sender and the address of a post, each in its color, in at most
/// `room` cells: each has half, and what one leaves the other may take.
fn parties(post: &Post, room: usize) -> Vec<Span<'static>> {
    let room = room.saturating_sub(3);
    let from_room = (room / 2).max(room.saturating_sub(cells(&post.to)));
    let to_room = room.saturating_sub(cells(&post.from).min(from_room));
    // A broadcast's address is nobody's name.
    let to_style = if crate::is_broadcast(&post.to) {
        bold()
    } else {
        Style::new().fg(hue(&post.to))
    };
    vec![
        Span::styled(tail(&post.from, from_room), bold().fg(hue(&post.from))),
        Span::styled(" → ", dim()),
        Span::styled(tail(&post.to, to_room), to_style),
    ]
}

/// Whom a broadcast reached and which of them have read it, in rows of at
/// most `room` cells: its address does not say.
fn reached(post: &Post, room: usize) -> Vec<Vec<Span<'static>>> {
    let mut rows: Vec<Vec<Span>> = Vec::new();
    let mut used = 0;
    for (mailbox, read) in &post.copies {
        let name = tail(mailbox, room.saturating_sub(2));
        let wide = 2 + cells(&name);
        match rows.last_mut() {
            Some(row) if used + 2 + wide <= room => {
                row.push(Span::raw("  "));
                used += 2 + wide;
            }
            _ => {
                rows.push(Vec::new());
                used = wide;
            }
        }
        let row = rows.last_mut().expect("one was pushed if there was none");
        row.extend(match read {
            Some(_) => [
                Span::styled("✓ ", Style::new().fg(Color::Green)),
                Span::styled(name, dim()),
            ],
            None => [
                Span::styled("● ", Style::new().fg(Color::Yellow)),
                Span::raw(name),
            ],
        });
    }
    rows
}

/// A post as the rows of a conversation: when, who to whom, what kind
/// and whether it was read; whom a broadcast reached; the `quote` of what
/// it answers, if there is one; its text.
fn post_rows(post: &Post, quote: &str, width: usize, zone: i64) -> Vec<Row<'static>> {
    let margin = || Span::raw(" ".repeat(INDENT));
    let inside = width.saturating_sub(INDENT);
    // The kind and the mark are what the row is read for: a narrow
    // terminal shortens the names, not them.
    let kind = cut(&post.kind, 12);
    let receipt = receipt(post);
    let names = inside.saturating_sub(2 + cells(&kind) + cells(&receipt.content));
    let mut first = vec![Span::styled(format!("{} ", clock(post.at, zone)), dim())];
    first.extend(parties(post, names));
    first.push(Span::raw("  "));
    first.push(Span::styled(kind, kind_style(&post.kind)));
    first.push(receipt);
    let mut rows = vec![Row::from(first)];
    if crate::is_broadcast(&post.to) {
        for names in reached(post, inside) {
            rows.push(Row::from_iter([margin()].into_iter().chain(names)));
        }
    }
    if !quote.is_empty() {
        let italic = dim().add_modifier(Modifier::ITALIC);
        rows.push(Row::from(vec![
            margin(),
            Span::styled(cut(quote, inside), italic),
        ]));
    }
    for line in &post.text {
        for row in wrap(line, inside) {
            rows.push(Row::from(vec![margin(), Span::raw(row)]));
        }
    }
    if !post.refs.is_empty() {
        let refs = cut(&format!("refs {}", post.refs), inside);
        rows.push(Row::from(vec![margin(), Span::styled(refs, dim())]));
    }
    rows
}

/// The lines of a tree, for the level of each of its posts from the top:
/// what stands before a row above the post, before its first row and
/// before those below that.
fn guides(levels: &[usize]) -> Vec<[String; 3]> {
    // Whether the tree goes on at a level, below the post looked at. A
    // post is one level below the one before it at most.
    let mut on = vec![false; levels.iter().max().map_or(0, |most| most + 1)];
    let mut guides: Vec<[String; 3]> = levels
        .iter()
        .rev()
        .map(|&level| {
            let bar = |on: bool| if on { "│  " } else { "   " };
            let row = match level {
                0 => Default::default(),
                _ => {
                    let above: String = on[1..level].iter().map(|on| bar(*on)).collect();
                    let head = if on[level] { "├─ " } else { "└─ " };
                    ["│  ", head, bar(on[level])].map(|last| format!("{above}{last}"))
                }
            };
            on[level] = true;
            on[level + 1..].fill(false);
            row
        })
        .collect();
    guides.reverse();
    guides
}

/// The row below the first post of a thread that folds its answers and
/// unfolds them. Folded, it says how the talk stands: how many of them
/// are unread and what the newest says.
fn fold_row(scene: &Scene, thread: &Thread, open: bool, width: usize) -> Row<'static> {
    let answers = || thread[1..].iter().map(|(index, _)| *index);
    let count = match answers().count() {
        1 => "1 reply".to_string(),
        n => format!("{n} replies"),
    };
    if open {
        return Row::from(Span::styled(cut(&format!("▾ {count}"), width), dim()));
    }
    let newest = &scene.posts[answers().max().expect("a thread that folds has answers")];
    let unread = answers().filter(|index| scene.posts[*index].waits(scene.here));
    let unread = match unread.count() {
        0 => String::new(),
        n => format!("●{n}  "),
    };
    // Of another day than the post above, the clock alone would mislead.
    let first = scene.posts[thread[0].0].at;
    let mut when = clock(newest.at, scene.zone);
    if day(first, scene.zone) != day(newest.at, scene.zone) {
        when = format!("{} {when}", &day(newest.at, scene.zone)[5..]);
    }
    let from = tail(&newest.from, (width / 4).max(10));
    let mut rest = width;
    let row: Vec<Span> = [
        (format!("▸ {count}  "), Style::new().fg(Color::Cyan)),
        (unread, Style::new().fg(Color::Yellow)),
        (format!("{when} "), dim()),
        (format!("{from}  "), bold().fg(hue(&newest.from))),
        (cut(&newest.kind, 12), kind_style(&newest.kind)),
        (format!(": {}", newest.headline()), Style::new()),
    ]
    .into_iter()
    .map(|(part, style)| {
        let part = cut(&part, rest);
        rest -= cells(&part);
        Span::styled(part, style)
    })
    .collect();
    Row::from(row)
}

/// The header in `width` cells: where the mail is gives way first, then
/// the start of the room's name, down to eight cells of it, so the
/// counts and the clock stay. Narrower than that, the row loses its end.
fn header_row(scene: &Scene, width: usize) -> Row<'static> {
    let unread: usize = scene.rooms.iter().map(|room| room.unread).sum();
    let badge = " owlpost ";
    let counts = format!(
        " {} agents  {} messages  {unread} unread",
        scene.here.len(),
        scene.posts.len(),
    );
    let live = format!("   live {}", &local(scene.now, scene.zone)[11..19]);
    let fixed = cells(badge) + cells(&counts) + cells(&scene.away) + cells(&live);
    let room = scene.rooms.get(scene.open).map(|room| {
        let name = tail(&room_name(room), width.saturating_sub(fixed + 4).max(8));
        format!("  {name}  ")
    });
    let room = room.unwrap_or_default();
    let store = Some(format!("   {}", scene.store))
        .filter(|store| fixed + cells(&room) + cells(store) <= width)
        .unwrap_or_default();
    Row::from(vec![
        Span::styled(badge, bold().fg(Color::Black).bg(Color::Yellow)),
        Span::styled(room, bold()),
        Span::styled(counts, dim()),
        Span::styled(scene.away.clone(), Style::new().fg(Color::Yellow)),
        Span::styled(format!("{store}{live}"), dim()),
    ])
}

/// `reovim # ux58`: a room by its repository and topic.
fn room_name(room: &Room) -> String {
    if room.repo.is_empty() {
        format!("# {}", room.title())
    } else {
        format!("{} # {}", room.repo, room.title())
    }
}

/// The listed rooms under their repositories, the room each row stands
/// for, and which row the open one is.
fn room_rows(scene: &Scene, width: usize) -> (Vec<Row<'static>>, Vec<Option<usize>>, usize) {
    let (mut rows, mut stands_for, mut open_row) = (Vec::new(), Vec::new(), 0);
    let mut repo: Option<&str> = None;
    for &index in scene.shown {
        let room = &scene.rooms[index];
        if repo != Some(room.repo.as_str()) {
            repo = Some(&room.repo);
            stands_for.push(None);
            rows.push(match room.repo.as_str() {
                "" => Row::from(Span::styled("no repository", dim())),
                name => Row::from(Span::styled(cut(name, width), bold())),
            });
        }
        let open = index == scene.open;
        if open {
            open_row = rows.len();
        }
        let unread = match room.unread {
            0 => "     ".to_string(),
            n @ 1..1000 => fit(&format!(" ●{n}"), 5),
            n => fit(&format!(" ●{}k", (n / 1000).min(99)), 5),
        };
        let age = ago(scene.now.saturating_sub(room.last));
        let topic = fit(room.title(), width.saturating_sub(2 + 4 + 5));
        stands_for.push(Some(index));
        // The open room is one bar, in whatever colors the terminal has.
        rows.push(if open {
            Row::from(format!("▸ {topic}{age:>4}{unread}"))
                .style(bold().add_modifier(Modifier::REVERSED))
        } else {
            Row::from(vec![
                Span::raw(format!("  {topic}")),
                Span::styled(format!("{age:>4}"), dim()),
                Span::styled(unread, Style::new().fg(Color::Yellow)),
            ])
        });
    }
    for note in scene.notes {
        // In two rows where it does not fit in one.
        let (first, rest) = match note.split_once(", ") {
            Some((first, rest)) if cells(note) > width => (first, Some(format!("  {rest}"))),
            _ => (note.as_str(), None),
        };
        for text in std::iter::once(first).chain(rest.as_deref()) {
            stands_for.push(None);
            rows.push(Row::from(Span::styled(cut(text, width), dim())));
        }
    }
    (rows, stands_for, open_row)
}

/// The people of the open room in `height` rows; when there are more,
/// the last row says how many.
fn people_rows(scene: &Scene, width: usize, height: usize) -> Vec<Row<'static>> {
    let name_cells = width.saturating_sub(2 + 7 + 8);
    let mut rows = vec![Row::from(Span::styled(
        format!("  {}{:>7}{:>8}", fit("", name_cells), "unread", "seen"),
        dim(),
    ))];
    for person in scene.people {
        let mark = if person.listening {
            Span::styled("● ", Style::new().fg(Color::Green))
        } else {
            Span::styled("○ ", dim())
        };
        let unread = match person.unread {
            0 => Span::styled(format!("{:>7}", "-"), dim()),
            n => Span::styled(format!("{n:>7}"), Style::new().fg(Color::Yellow)),
        };
        let seen = match (person.listening, person.gone.as_str(), person.seen) {
            (true, _, _) => "now".to_string(),
            (_, gone, _) if !gone.is_empty() => gone.to_string(),
            (_, _, Some(at)) => ago(scene.now.saturating_sub(at)),
            (_, _, None) => "never".to_string(),
        };
        let name = fit(&tail(&person.name, name_cells), name_cells);
        rows.push(Row::from(vec![
            mark,
            Span::styled(name, bold().fg(hue(&person.name))),
            unread,
            Span::styled(format!("{seen:>8}"), dim()),
        ]));
    }
    if rows.len() > height && height >= 2 {
        let more = rows.len() - (height - 1);
        rows.truncate(height - 1);
        rows.push(Row::from(Span::styled(format!("  and {more} more"), dim())));
    }
    rows
}

/// The newest posts of all rooms, one row each, and the room of each.
/// Who it was sent to is left to the room: the row is for what was said.
fn latest_rows(
    scene: &Scene,
    width: usize,
    height: usize,
) -> (Vec<Row<'static>>, Vec<Option<usize>>) {
    let mut room_of = vec![usize::MAX; scene.posts.len()];
    for (index, room) in scene.rooms.iter().enumerate() {
        for post in &room.posts {
            room_of[*post] = index;
        }
    }
    let from = scene.posts.len().saturating_sub(height);
    let stands_for = room_of[from..]
        .iter()
        .map(|room| Some(*room).filter(|room| *room < scene.rooms.len()))
        .collect();
    let rows = scene.posts[from..]
        .iter()
        .zip(&room_of[from..])
        .map(|(post, room)| {
            let room = scene.rooms.get(*room).map(room_name).unwrap_or_default();
            // A narrow row shortens the names before it loses the text.
            let room = tail(&room, (width / 3).max(10));
            let from = tail(&post.from, (width / 4).max(10));
            let kind = cut(&post.kind, 12);
            let used = INDENT + cells(&room) + 2 + cells(&from) + 2 + cells(&kind);
            let rest = cut(
                &format!(": {}", post.headline()),
                width.saturating_sub(used),
            );
            Row::from(vec![
                Span::styled(format!("{} ", clock(post.at, scene.zone)), dim()),
                Span::styled(format!("{room}  "), Style::new().fg(Color::Cyan)),
                Span::styled(format!("{from}  "), bold().fg(hue(&post.from))),
                Span::styled(kind, kind_style(&post.kind)),
                Span::raw(rest),
            ])
        })
        .collect();
    (rows, stands_for)
}

/// A room as rows.
#[derive(Default)]
struct RoomRows {
    rows: Vec<Row<'static>>,
    /// For each row that folds a thread, the first post of that.
    folds: Vec<Option<usize>>,
    /// The post each row belongs to.
    posts: Vec<usize>,
    /// Where each post begins; one that is folded is where its thread's
    /// row for that is.
    starts: HashMap<usize, usize>,
}

impl RoomRows {
    fn push(&mut self, post: usize, row: Row<'static>) {
        self.starts.entry(post).or_insert(self.rows.len());
        self.rows.push(row);
        self.folds.push(None);
        self.posts.push(post);
    }

    /// Where a post's row is. One that has fewer rows now, as in a wider
    /// pane, is at its last; one that is folded, at its thread's row for
    /// that.
    fn find(&self, post: usize, row: usize) -> Option<usize> {
        let start = *self.starts.get(&post)?;
        let rows = self.posts[start..].iter().take_while(|of| **of == post);
        Some(start + row.min(rows.count().saturating_sub(1)))
    }
}

/// The threads of the open room as rows, with a rule where the day is
/// another than that of the post above.
// ponytail: every post of the room is wrapped anew for each frame, so a
// frame costs as much as the room is long: a quarter of a second for
// 20,000 posts, one frame a second when nothing is pressed. Keep the rows
// between frames when rooms of that size have to scroll smoothly.
fn open_rows(scene: &Scene, room: &Room, width: usize) -> RoomRows {
    let by_id: HashMap<&str, &Post> = scene
        .posts
        .iter()
        .map(|post| (post.id.as_str(), post))
        .collect();
    let mut rows = RoomRows::default();
    let mut shown: Option<String> = None;
    for thread in room.threads(scene.posts) {
        let first = thread[0].0;
        let open = scene.opened.get(&scene.posts[first].id) == Some(&true);
        // The lines of the tree take a quarter of the width at most.
        // Deeper answers stand below each other.
        let levels: Vec<usize> = thread
            .iter()
            .map(|(_, depth)| (*depth).min(width / (4 * STEP)))
            .collect();
        let shows = if open { thread.len() } else { 1 };
        // The gap between two threads goes with the lower one: with the
        // gap at the top of the pane, that is the one in sight.
        if !rows.rows.is_empty() {
            rows.push(first, Row::default());
        }
        for (((index, depth), level), [above, head, below]) in
            thread.iter().zip(&levels).zip(guides(&levels)).take(shows)
        {
            let post = &scene.posts[*index];
            let date = day(post.at, scene.zone);
            if shown.as_ref() != Some(&date) {
                let rule = format!("{above}── {date} ──");
                rows.push(*index, Row::from(Span::styled(rule, dim())));
                shown = Some(date);
            }
            // Where the tree does not show what a post answers, it says so.
            let quote = match by_id.get(post.re.as_str()) {
                _ if post.re.is_empty() || (*depth > 0 && level == depth) => String::new(),
                Some(asked) => format!("↳ {}: {}", asked.from, asked.headline()),
                // The answered message is gone; its id is what is left.
                None => format!("↳ {}", post.re.get(..8).unwrap_or(&post.re)),
            };
            let inside = width.saturating_sub(level * STEP);
            for (at, mut row) in post_rows(post, &quote, inside, scene.zone)
                .into_iter()
                .enumerate()
            {
                let guide = if at == 0 { &head } else { &below };
                row.spans.insert(0, Span::styled(guide.clone(), dim()));
                rows.push(*index, row);
            }
            if *index == first && thread.len() > 1 {
                let at = rows.rows.len();
                rows.push(first, fold_row(scene, &thread, open, width));
                rows.folds[at] = Some(first);
                if !open {
                    let folded = thread[1..].iter().map(|(index, _)| (*index, at));
                    rows.starts.extend(folded);
                }
            }
        }
    }
    rows
}

/// The size of a pane out of the `whole` it shares with another: the one
/// chosen or the usual one, as far as both keep the `least` a pane needs.
fn size(chosen: Option<u16>, usual: u16, least: u16, whole: u16) -> u16 {
    let size = chosen.unwrap_or(usual).max(least);
    size.min(whole.saturating_sub(least))
}

pub fn draw(frame: &mut Frame, scene: &Scene) -> Drawn {
    let [header, body, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    frame.render_widget(
        Paragraph::new(header_row(scene, header.width as usize)),
        header,
    );
    // No wider than the 80 columns a terminal starts with.
    frame.render_widget(
        Paragraph::new(
            "q quit  ↑↓ room  tab repo  o online  a all  PgUp/Dn  f replies  <>-+[] size",
        )
        .style(dim()),
        keys,
    );
    let [side, people, latest] = scene.sizes;
    let side = size(side, (body.width / 3).clamp(28, 40), 20, body.width);
    let usual = (scene.people.len() as u16 + 3).min(body.height / 2);
    let people = size(people, usual, 3, body.height);
    let usual = (u32::from(body.height) * 28 / 100) as u16;
    let latest = size(latest, usual, 3, body.height);
    let sizes = [side, people, latest];
    let [left, right] =
        Layout::horizontal([Constraint::Length(side), Constraint::Min(0)]).areas(body);
    let [rooms, people] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(people)]).areas(left);
    let [open, latest] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(latest)]).areas(right);

    // A quiet frame: what is said stands out, not the box around it.
    let pane = |frame: &mut Frame, area: Rect, title: String, rows: Vec<Row<'static>>| {
        let block = Block::bordered()
            .border_style(dim())
            .title(Span::styled(title, Style::reset()));
        frame.render_widget(Paragraph::new(rows).block(block), area);
    };
    let inner = |area: Rect| Block::bordered().inner(area);

    // The rooms, with the open one in sight.
    let space = inner(rooms);
    let (rows, stands_for, open_row) = room_rows(scene, space.width as usize);
    let height = space.height as usize;
    let top = open_row
        .saturating_sub(height / 2)
        .min(rows.len().saturating_sub(height));
    let rows = rows.into_iter().skip(top).take(height).collect();
    let mut drawn = Drawn {
        rooms: (
            space,
            stands_for.into_iter().skip(top).take(height).collect(),
        ),
        sizes,
        panes: [rooms, people, open, latest],
        ..Drawn::default()
    };
    let (listed, left) = (scene.listed, scene.rooms.len() - scene.listed);
    let title = match (scene.filter, left) {
        (Filter::Online, _) => format!(" Rooms online {listed}, {left} not (o) "),
        (_, 0) => format!(" Rooms {listed} "),
        _ => format!(" Rooms {listed}, {left} quiet (a) "),
    };
    pane(frame, rooms, title, rows);

    let space = inner(people);
    let rows = people_rows(scene, space.width as usize, space.height as usize);
    let title = match scene.filter {
        Filter::Online => " People online ",
        _ => " People ",
    };
    pane(frame, people, title.to_string(), rows);

    let space = inner(latest);
    let (rows, stands_for) = latest_rows(scene, space.width as usize, space.height as usize);
    drawn.latest = (space, stands_for);
    pane(frame, latest, " Latest ".to_string(), rows);

    let space = inner(open);
    drawn.page = space.height as usize;
    let page = drawn.page;
    let Some(room) = scene.rooms.get(scene.open) else {
        let rows = vec![
            Row::default(),
            Row::from("  No mail here yet."),
            Row::from(Span::styled(
                "  Agents write with `owl send`; a room opens with the first message.",
                dim(),
            )),
        ];
        pane(frame, open, " owl view ".to_string(), rows);
        return drawn;
    };
    let rows = open_rows(scene, room, space.width as usize);
    let most = rows.rows.len().saturating_sub(page);
    let kept = scene.place.and_then(|(id, row)| {
        let post = room.posts.iter().find(|at| scene.posts[**at].id == *id)?;
        rows.find(*post, *row)
    });
    let scroll = match kept {
        Some(top) => most.saturating_sub(top),
        None => scene.scroll.min(most),
    };
    let top = most - scroll;
    let place = rows.posts.get(top).map(|post| {
        let id = scene.posts[*post].id.clone();
        (id, top - rows.starts[post])
    });
    let title = match scroll {
        0 => format!(" {}  {} posts ", room_name(room), room.posts.len()),
        up => format!(" {}  {} posts  ↑{up} ", room_name(room), room.posts.len()),
    };
    let folds = rows.folds.into_iter().skip(top).take(page).collect();
    let rows = rows.rows.into_iter().skip(top).take(page).collect();
    pane(frame, open, title, rows);
    Drawn {
        most,
        scroll,
        place,
        threads: (space, folds),
        ..drawn
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;

    use super::*;
    use crate::view::rooms::{
        Places,
        tests::{agent, counted, everybody, post},
    };

    /// The screen as lines of text.
    fn text(buffer: &Buffer) -> Vec<String> {
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .filter_map(|x| buffer.cell((x, y)).map(|cell| cell.symbol()))
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    fn paint(scene: &Scene, width: u16, height: u16) -> (Buffer, Drawn) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut drawn = Drawn::default();
        terminal.draw(|frame| drawn = draw(frame, scene)).unwrap();
        (terminal.backend().buffer().clone(), drawn)
    }

    /// A lead and two workers in one repository, as the README shows them.
    fn talk() -> (Vec<Post>, Places, Vec<Person>) {
        let t0 = 1_797_840_000; // 2026-12-21T08:00:00Z
        let said =
            |at: u64, from: &str, to: &str, task: &str, kind: &str, re: usize, text: &[&str]| {
                let mut post = post(t0 + at, from, to, task, true);
                post.kind = kind.into();
                post.text = text.iter().map(|line| line.to_string()).collect();
                if re > 0 {
                    post.re = format!("{:08}-0000-4000-8000-000000000000", t0 + re as u64);
                }
                post
            };
        let (lead, auth, port) = ("atlas-master", "atlas-auth-login", "atlas-api-port");
        let mut posts = vec![
            said(
                0,
                lead,
                auth,
                "login",
                "hello",
                0,
                &[
                    "name: atlas-auth-login",
                    "task: login",
                    "brief: plans/login.md",
                ],
            ),
            said(
                41,
                auth,
                lead,
                "login",
                "hello-ack",
                0,
                &["epoch: 3fa9c1d0"],
            ),
            said(
                60,
                lead,
                port,
                "port",
                "hello",
                0,
                &["name: atlas-api-port", "task: port"],
            ),
            said(
                95,
                port,
                lead,
                "port",
                "hello-ack",
                60,
                &["epoch: 7b20e4aa"],
            ),
            said(
                400,
                port,
                lead,
                "port",
                "question",
                0,
                &[
                    "Which port does the dev server take?",
                    "",
                    "4700 is used by the mail tests, 4701 is free.",
                ],
            ),
            said(
                460,
                lead,
                port,
                "port",
                "answer",
                400,
                &["Take 4701.", "", "Say so in docs/ports.md as well."],
            ),
            said(
                1300,
                port,
                lead,
                "port",
                "done",
                0,
                &[
                    "The dev server listens on 4701.",
                    "",
                    "cargo test: 212 passed. Report in .owl/report.md.",
                ],
            ),
            said(
                1500,
                auth,
                lead,
                "login",
                "question",
                0,
                &["Should a wrong password count against the rate limit?"],
            ),
            said(
                1560,
                lead,
                auth,
                "login",
                "answer",
                1500,
                &[
                    "Yes: five tries a minute, per account.",
                    "",
                    "    limit = Limit::per_minute(5)",
                ],
            ),
            said(
                1600,
                lead,
                "atlas-*",
                "",
                "rebase",
                0,
                &["master moved to 4be1f02: rebase before you go on."],
            ),
            said(
                2400,
                auth,
                lead,
                "login",
                "blocked",
                0,
                &[
                    "The session table has no column for the device.",
                    "",
                    "A migration is needed first; that is outside my task.",
                ],
            ),
            said(
                2460,
                lead,
                auth,
                "login",
                "fix",
                2400,
                &["Add the column in this lane: migration 0007."],
            ),
        ];
        posts[1].re = posts[0].id.clone();
        posts[9].copies = vec![(auth.into(), Some(t0 + 1700)), (port.into(), None)];
        posts[11].copies = vec![(auth.into(), None)];
        posts[11].refs = "file:migrations/0007_device.sql".into();
        let places = Places::of(&[lead, auth, port].map(|name| agent(name, "", Some("atlas"))));
        let person = |name: &str, listening, seen, unread, gone: &str| Person {
            name: name.into(),
            listening,
            seen,
            unread,
            gone: gone.into(),
        };
        let people = vec![
            person(lead, true, Some(t0 + 2500), 0, ""),
            person(auth, false, Some(t0 + 2380), 1, ""),
        ];
        (posts, places, people)
    }

    /// Every thread open.
    fn all_open(posts: &[Post]) -> HashMap<String, bool> {
        posts.iter().map(|post| (post.id.clone(), true)).collect()
    }

    fn scene<'a>(
        posts: &'a [Post],
        rooms: &'a [Room],
        people: &'a [Person],
        open: usize,
    ) -> Scene<'a> {
        Scene {
            store: "~/.local/share/owlpost".into(),
            away: String::new(),
            notes: &[],
            here: Box::leak(Box::new(everybody(posts))),
            posts,
            rooms,
            shown: Vec::leak((0..rooms.len()).collect()),
            listed: rooms.len(),
            filter: Filter::Recent,
            open,
            people,
            opened: Box::leak(Box::new(all_open(posts))),
            scroll: 0,
            place: None,
            sizes: Sizes::default(),
            now: 1_797_840_000 + 2500,
            zone: 9 * 3600,
        }
    }

    #[test]
    fn a_room_reads_as_a_conversation() {
        let (posts, places, people) = talk();
        let rooms = counted(&posts, &places);
        let open = rooms.iter().position(|room| room.topic == "login").unwrap();
        let (buffer, drawn) = paint(&scene(&posts, &rooms, &people, open), 120, 60);
        let screen = text(&buffer).join("\n");
        for part in [
            " owlpost   atlas # login",
            "3 agents  12 messages  2 unread",
            "live 17:41:40",
            // The rooms of the repository, the newest first, and the open one.
            "│atlas",
            "▸ login",
            "●1",
            "  general",
            "  port",
            // Who is in it, and whether they listen.
            "● atlas-master",
            "○ atlas-auth-login",
            // A post: local time, who to whom, the kind, read or not.
            "17:25 atlas-auth-login → atlas-master  question ✓",
            // An answer is below what it answers, in a tree that folds.
            "│▾ 1 reply ",
            "│└─ 17:41 atlas-master → atlas-auth-login  fix ●",
            "│         Add the column in this lane: migration 0007.",
            "│         refs file:migrations/0007_device.sql",
            "    limit = Limit::per_minute(5)",
            "── 2026-12-21 ──",
            // The newest mail of all rooms, below.
            "atlas # general  atlas-master  rebase: master moved",
            "q quit  ↑↓ room",
        ] {
            assert!(screen.contains(part), "no {part:?} in:\n{screen}");
        }
        assert_eq!(drawn.most, 0, "the whole room fits:\n{screen}");
        // A click finds its room: a row of the list, or a line of the
        // latest mail. A repository's name and the open room's text are
        // no room.
        let row_of = |part: &str| {
            let rows = text(&buffer);
            rows.iter().position(|row| row.contains(part)).unwrap() as u16
        };
        let port = rooms.iter().position(|room| room.topic == "port");
        let general = rooms.iter().position(|room| room.topic.is_empty());
        assert_eq!(drawn.room_at(4, row_of("│  port")), port);
        assert_eq!(drawn.room_at(4, row_of("│atlas")), None);
        assert_eq!(drawn.room_at(60, row_of("rebase: master moved")), general);
        assert_eq!(
            drawn.room_at(60, row_of("Add the column in this lane")),
            None
        );
        assert!(drawn.in_rooms(4, row_of("│  port")) && !drawn.in_rooms(60, 5));
        // So does one on the row that folds a thread; no other row does.
        assert_eq!(
            drawn.thread_at(60, row_of("▾ 1 reply")),
            Some(rooms[open].posts[0])
        );
        assert_eq!(drawn.thread_at(4, row_of("▾ 1 reply")), None);
        assert_eq!(drawn.thread_at(60, row_of("▾ 1 reply") + 1), None);
        // A name has one color, wherever it stands.
        assert_eq!(hue("atlas-master"), hue("atlas-master"));
    }

    /// The open room's rows as text: no frame, no other pane.
    fn room_text(scene: &Scene, width: usize) -> (Vec<String>, Vec<Option<usize>>) {
        let rows = open_rows(scene, &scene.rooms[scene.open], width);
        let text = rows.rows.iter().map(|row| row.to_string());
        (text.map(|row| row.trim_end().into()).collect(), rows.folds)
    }

    #[test]
    fn answers_are_a_tree_that_folds() {
        let t0 = 1_797_840_000; // 2026-12-21T08:00:00Z
        let said = |at: u64, from: &str, to: &str, re: u64, read: bool| {
            let mut said = post(t0 + at, from, to, "t", read);
            said.text = vec![format!("at {at}")];
            if re > 0 {
                said.re = post(t0 + re, "", "", "", true).id;
            }
            said
        };
        let day = 86_400;
        let posts = vec![
            said(60, "a", "b", 0, true),
            said(120, "b", "a", 60, true),
            said(180, "a", "b", 120, true),
            // Answers a message that is no more.
            said(240, "c", "a", 1, true),
            said(day, "b", "a", 60, false),
        ];
        let places = Places::default();
        let rooms = counted(&posts, &places);
        let mut scene = scene(&posts, &rooms, &[], 0);
        scene.zone = 0;
        let (rows, folds) = room_text(&scene, 60);
        assert_eq!(
            rows,
            [
                "── 2026-12-21 ──",
                "08:04 c → a  note ✓",
                "      ↳ 17978400",
                "      at 240",
                "",
                "08:01 a → b  note ✓",
                "      at 60",
                "▾ 3 replies",
                "├─ 08:02 b → a  note ✓",
                "│        at 120",
                "│  └─ 08:03 a → b  note ✓",
                "│           at 180",
                "│  ── 2026-12-22 ──",
                "└─ 08:00 b → a  note ●",
                "         at 86400",
            ]
        );
        let folding: Vec<usize> = (0..folds.len()).filter(|at| folds[*at].is_some()).collect();
        assert_eq!(
            (folding, folds[7], folds.len()),
            (vec![7], Some(0), rows.len())
        );
        // Folded, the thread is its first post and how the talk stands:
        // what is unread, and the newest, with its day when that is another.
        let none = HashMap::new();
        scene.opened = &none;
        let (rows, folds) = room_text(&scene, 60);
        assert_eq!(
            rows[5..],
            [
                "08:01 a → b  note ✓",
                "      at 60",
                "▸ 3 replies  ●1  12-22 08:00 b  note: at 86400",
            ]
        );
        assert_eq!(folds[7], Some(0));
        // It counts answers, not the mailboxes one of them lies in.
        let mut cast = posts.clone();
        cast[4].copies = vec![("a".into(), None), ("c".into(), None)];
        scene.posts = &cast;
        assert_eq!(room_text(&scene, 60).0[7], rows[7]);
        scene.posts = &posts;
        assert_eq!(room_text(&scene, 20).0[7], "▸ 3 replies  ●1  12-");
        // Where there is no room for the tree, an answer is quoted again.
        let open = all_open(&posts);
        scene.opened = &open;
        let rows = room_text(&scene, 23).0;
        for part in ["├─ 08:03 a → b  note ✓", "│        ↳ b: at 120"] {
            assert!(rows.iter().any(|row| row == part), "no {part} in {rows:#?}");
        }
    }

    #[test]
    fn what_was_clicked_stays_where_it_is() {
        let (posts, places, people) = talk();
        let rooms = counted(&posts, &places);
        let open = rooms.iter().position(|room| room.topic == "login").unwrap();
        let none = HashMap::new();
        let mut scene = scene(&posts, &rooms, &people, open);
        scene.opened = &none;
        scene.scroll = usize::MAX;
        let row_of = |scene: &Scene, part: &str| {
            let (buffer, drawn) = paint(scene, 100, 20);
            let rows = text(&buffer);
            let at = rows.iter().position(|row| row.contains(part));
            (at.expect(part), drawn)
        };
        let (at, drawn) = row_of(&scene, "▸ 1 reply");
        let first = drawn.thread_at(60, at as u16).unwrap();
        // As the viewer does for a click: it opens, and the rows above it
        // have not moved, though there are more below.
        let opened = HashMap::from([(posts[first].id.clone(), true)]);
        scene.opened = &opened;
        scene.place = drawn.place.as_ref();
        let (now, more) = row_of(&scene, "▾ 1 reply");
        assert_eq!(now, at);
        assert!(more.most > drawn.most && more.scroll > drawn.scroll);
    }

    #[test]
    fn what_is_read_stays_where_it_is_and_the_newest_is_at_the_end() {
        let said = |at: u64, re: u64| {
            let mut said = post(1_797_840_000 + at, "a", "b", "", true);
            said.text = vec![format!("at {at}.")];
            if re > 0 {
                said.re = post(1_797_840_000 + re, "", "", "", true).id;
            }
            said
        };
        // An old post with many answers, then talk about something else.
        let mut posts = vec![said(1, 0)];
        posts.extend((2..=9).map(|at| said(at, 1)));
        posts.extend((10..=30).map(|at| said(at, 0)));
        let look = |posts: &[Post], open: bool, scroll, place: Option<&Place>| {
            let rooms = counted(posts, &Places::default());
            let mut scene = scene(posts, &rooms, &[], 0);
            let opened = HashMap::from([(posts[0].id.clone(), open)]);
            (scene.opened, scene.scroll, scene.place) = (&opened, scroll, place);
            let (buffer, drawn) = paint(&scene, 100, 24);
            // The rows of the open room.
            let rows = text(&buffer).into_iter().skip(2).take(drawn.page);
            let rows: Vec<String> = rows.map(|row| row.chars().skip(34).collect()).collect();
            (rows, drawn)
        };
        let (before, drawn) = look(&posts, false, 24, None);
        // The old post is answered: its thread goes to the end and opens.
        // Who reads further up sees the same rows as before.
        posts.push(said(31, 3));
        let (after, moved) = look(&posts, true, 24, drawn.place.as_ref());
        assert_eq!(before, after);
        assert!(moved.scroll > drawn.scroll && moved.place == drawn.place);
        // At the end is what came last, though it answers an early answer.
        let (end, _) = look(&posts, true, 0, None);
        let last = end.iter().rposition(|row| row.contains(" at ")).unwrap();
        assert!(end[last].contains("at 31."), "{end:#?}");
        // An answer that is folded away leaves the row that unfolds it.
        let (_, answers) = look(&posts, true, 6, None);
        let (folded, _) = look(&posts, false, 6, answers.place.as_ref());
        assert!(folded.iter().any(|row| row.contains("▸ 9 replies")));
        let at = (posts[2].id.clone(), 1);
        let rooms = counted(&posts, &Places::default());
        let mut scene = scene(&posts, &rooms, &[], 0);
        let none = HashMap::new();
        scene.opened = &none;
        let rows = open_rows(&scene, &rooms[0], 60);
        assert_eq!(rows.folds[rows.find(2, at.1).unwrap()], Some(0));
        // A post that takes fewer rows than it did is at its last one, and
        // the gap above a thread is that thread's.
        let last = rows.find(20, 99).unwrap();
        assert_eq!((rows.posts[last], rows.posts[last + 1]), (20, 21));
        assert_eq!(rows.find(21, 0), Some(last + 1));
    }

    #[test]
    fn a_broadcast_says_whom_it_reached_and_who_has_read_it() {
        let mut cast = post(1_797_840_000, "atlas-master", "atlas-*-mgr-*", "", true);
        cast.copies = ["atlas-homes-mgr-21", "atlas-nav-mgr-25", "atlas-try-mgr-30"]
            .map(|name| (name.to_string(), None))
            .to_vec();
        cast.copies[1].1 = Some(1_797_840_100);
        let shown = |post: &Post, width| -> Vec<String> {
            let rows = post_rows(post, "", width, 0);
            rows.iter().map(|row| row.to_string()).collect()
        };
        assert_eq!(
            shown(&cast, 80)[..3],
            [
                "08:00 atlas-master → atlas-*-mgr-*  note ● 1/3 read",
                "      ● atlas-homes-mgr-21  ✓ atlas-nav-mgr-25  ● atlas-try-mgr-30",
                "      post 1797840000",
            ]
        );
        // The names go on in the next row, and one too long loses its start.
        assert_eq!(
            shown(&cast, 46)[1..3],
            [
                "      ● atlas-homes-mgr-21  ✓ atlas-nav-mgr-25",
                "      ● atlas-try-mgr-30",
            ]
        );
        assert_eq!(shown(&cast, 20)[1], "      ● …omes-mgr-21");
        // A pattern that fits one agent is as little a name; a name is one.
        cast.copies.truncate(1);
        assert_eq!(shown(&cast, 80)[1], "      ● atlas-homes-mgr-21");
        cast.to = "atlas-homes-mgr-21".into();
        assert_eq!(shown(&cast, 80)[1], "      post 1797840000");
    }

    #[test]
    fn a_quiet_room_is_counted_not_listed() {
        let (posts, places, people) = talk();
        let rooms = counted(&posts, &places);
        let at = |topic: &str| rooms.iter().position(|room| room.topic == topic);
        let mut scene = scene(&posts, &rooms, &people, 0);
        let shown = [at("login").unwrap(), at("port").unwrap()];
        (scene.shown, scene.listed) = (&shown, 2);
        let (buffer, drawn) = paint(&scene, 120, 42);
        let screen = text(&buffer);
        assert!(
            screen[1].starts_with("┌ Rooms 2, 1 quiet (a) ─"),
            "{screen:#?}"
        );
        assert!(screen.iter().all(|row| !row.starts_with("│  general")));
        scene.filter = Filter::Online;
        let online = text(&paint(&scene, 120, 42).0);
        assert!(online[1].starts_with("┌ Rooms online 2, 1 not (o) ─"));
        assert!(
            online
                .iter()
                .any(|row| row.starts_with("┌ People online ─"))
        );
        // A click finds the room of its row, and the latest mail still
        // names a room that is not listed.
        let row = screen.iter().position(|row| row.starts_with("│  port"));
        assert_eq!(drawn.room_at(4, row.unwrap() as u16), at("port"));
        assert!(
            screen
                .iter()
                .any(|row| row.contains("atlas # general  atlas-master"))
        );
    }

    #[test]
    fn a_long_room_scrolls_and_a_small_terminal_holds() {
        let (posts, places, people) = talk();
        let rooms = counted(&posts, &places);
        let open = rooms.iter().position(|room| room.topic == "login").unwrap();
        let mut scene = scene(&posts, &rooms, &people, open);
        let (buffer, drawn) = paint(&scene, 80, 16);
        assert!(drawn.most > 0 && text(&buffer).join("\n").contains("0007_device.sql"));
        // Scrolled as far as it goes, the first post is in sight and the
        // newest is not.
        scene.scroll = usize::MAX;
        let screen = text(&paint(&scene, 80, 16).0).join("\n");
        assert!(
            screen.contains("hello") && !screen.contains("0007_device.sql"),
            "{screen}"
        );
        assert!(screen.contains(&format!("↑{}", drawn.most)), "{screen}");
        // No size is too small to paint, and no store too empty.
        for (width, height) in [(1, 1), (10, 3), (30, 8), (200, 60)] {
            paint(&scene, width, height);
        }
        let empty = Scene {
            posts: &[],
            rooms: &[],
            shown: &[],
            listed: 0,
            filter: Filter::Recent,
            people: &[],
            ..scene
        };
        assert!(
            text(&paint(&empty, 100, 20).0)
                .join("\n")
                .contains("No mail here yet.")
        );
    }

    #[test]
    fn a_narrow_terminal_shortens_names_not_what_a_row_is_read_for() {
        let (mut posts, _, _) = talk();
        // An agent is named after its repository, worktree and task.
        let long = |name: &str| name.replace("atlas-", "atlas-feat-view-");
        let places = Places::of(
            &["atlas-master", "atlas-auth-login", "atlas-api-port"]
                .map(|name| agent(&long(name), "", Some("atlas"))),
        );
        for post in &mut posts {
            for name in [&mut post.from, &mut post.to] {
                *name = long(name);
            }
            for (mailbox, _) in &mut post.copies {
                *mailbox = long(mailbox);
            }
        }
        let rooms = counted(&posts, &places);
        let open = rooms.iter().position(|room| room.topic == "login").unwrap();
        let person = |name: &str| Person {
            name: name.into(),
            listening: false,
            seen: None,
            unread: 0,
            gone: String::new(),
        };
        let people: Vec<Person> = (1..=9)
            .map(|n| person(&format!("atlas-feat-view-worker-{n}")))
            .collect();
        let (buffer, _) = paint(&scene(&posts, &rooms, &people, open), 80, 24);
        let screen = text(&buffer).join("\n");
        for part in [
            // The header keeps its clock and the keys their last word.
            "live 17:41:40",
            "<>-+[] size",
            // A post keeps its kind and its mark; the names lose their start.
            "17:40 …iew-auth-login → …at-view-master  blocked ✓│",
            "└─ 17:41 …at-view-master → …view-auth-login  fix ●│",
            // The people are told apart by the end of their names, and
            // those the pane has no row for are counted.
            "○ …worker-1",
            "○ …worker-2",
            "○ …worker-7",
            "and 2 more",
            // The latest mail still has some of what was said.
            "17:41 atlas # login  …view-master  fix: Add the",
        ] {
            assert!(screen.contains(part), "no {part:?} in:\n{screen}");
        }
        assert!(!screen.contains("worker-8"), "{screen}");
        assert_eq!(
            (tail("atlas-master", 8), tail("abc", 0)),
            ("…-master".to_string(), String::new())
        );
    }

    #[test]
    fn the_header_keeps_its_clock_whatever_the_room_is_called() {
        let (mut posts, places, people) = talk();
        for post in &mut posts {
            post.task = format!("{}-of-the-feature-that-has-a-long-name", post.task);
        }
        let rooms = counted(&posts, &places);
        let top = |width| text(&paint(&scene(&posts, &rooms, &people, 0), width, 24).0)[0].clone();
        assert_eq!(
            top(80),
            " owlpost   …at-has-a-long-name   3 agents  12 messages  2 unread   live 17:41:40"
                .trim_end()
        );
        // Too narrow for the counts and eight cells of the name, the
        // name is as short as it gets and the row loses its end.
        assert_eq!(top(40), " owlpost   …ng-name   3 agents  12 messa");
        // A row is measured as ratatui draws it, whatever that makes of a
        // half-width kana with its sound mark.
        let kana = "ﾊﾟﾊﾟﾊﾟ";
        let mut row = Buffer::empty(ratatui::layout::Rect::new(0, 0, 20, 1));
        let (end, _) = row.set_stringn(0, 0, kana, 20, Style::default());
        assert_eq!(cells(kana), usize::from(end));
    }

    #[test]
    fn odd_times_and_counts_keep_their_columns() {
        // A file may claim to be from any year.
        assert_eq!(day(u64::MAX, 0), "9999-12-31");
        assert_eq!(clock(u64::MAX, 9 * 3600), "23:59");
        assert_eq!(
            (ago(86_400 * 999), ago(86_400 * 20_808)),
            ("999d".to_string(), "57y".to_string())
        );
        let (posts, places, people) = talk();
        let mut rooms = counted(&posts, &places);
        rooms[1].unread = 123_456;
        let screen = text(&paint(&scene(&posts, &rooms, &people, 0), 120, 40).0).join("\n");
        assert!(screen.contains(" ●99k│"), "{screen}");
    }

    #[test]
    fn text_wraps_by_what_the_terminal_draws() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("    let x = 1;", 40), ["    let x = 1;"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 10), [""]);
        // A Korean letter takes two cells.
        assert_eq!(wrap("가나다라 마바", 6), ["가나다", "라", "마바"]);
        assert_eq!(
            (cut("가나다", 5), fit("ab", 4)),
            ("가나".to_string(), "ab  ".to_string())
        );
        // A sign with the mark that makes a picture of it takes two cells,
        // though neither of its two characters does.
        assert_eq!(wrap("⚠️⚠️ ab", 5), ["⚠️⚠️", "ab"]);
        // A control character is not drawn, so it takes no cell.
        assert_eq!(fit("a\u{1b}b", 4), "ab  ");
    }

    #[test]
    fn the_borders_between_the_panes_move() {
        let (posts, places, people) = talk();
        let rooms = counted(&posts, &places);
        let mut scene = scene(&posts, &rooms, &people, 0);
        let drawn = paint(&scene, 120, 42).1;
        assert_eq!(drawn.sizes, [40, 5, 11]);
        // Both cells of a border take hold of it, wherever along it. The
        // body is from row 1 to row 40.
        for (column, row, edge) in [
            (39, 10, Some(Edge::Side)),
            (40, 38, Some(Edge::Side)),
            (41, 10, None),
            (10, 35, Some(Edge::People)),
            (10, 36, Some(Edge::People)),
            (10, 34, None),
            (80, 29, Some(Edge::Latest)),
            (80, 30, Some(Edge::Latest)),
            (80, 31, None),
            // The header and the keys are no pane.
            (40, 0, None),
            (40, 41, None),
        ] {
            assert_eq!(drawn.edge_at(column, row), edge, "{column}, {row}");
        }
        // Each size is as chosen, and the pane beside it has the rest.
        scene.sizes = [Some(60), Some(12), Some(20)];
        let (buffer, drawn) = paint(&scene, 120, 42);
        assert_eq!(drawn.sizes, [60, 12, 20]);
        let screen = text(&buffer);
        assert!(screen[1].chars().nth(60) == Some('┌'), "{screen:#?}");
        assert!(screen[29].starts_with("┌ People "), "{screen:#?}");
        assert!(screen[21].contains("┌ Latest "), "{screen:#?}");
        // No pane is pushed out, and none is where there is room for one.
        scene.sizes = [Some(u16::MAX); 3];
        assert_eq!(paint(&scene, 120, 42).1.sizes, [100, 37, 37]);
        scene.sizes = [Some(0); 3];
        assert_eq!(paint(&scene, 120, 42).1.sizes, [20, 3, 3]);
        // What a key adds is added on a narrow terminal too.
        scene.sizes = Sizes::default();
        let side = paint(&scene, 40, 24).1.sizes[0];
        scene.sizes[0] = Some(side + 2);
        assert!(paint(&scene, 40, 24).1.sizes[0] >= side);
        for sizes in [[Some(0); 3], [Some(u16::MAX); 3], [None; 3]] {
            scene.sizes = sizes;
            for (width, height) in [(1, 1), (3, 4), (10, 3), (30, 8), (45, 60)] {
                paint(&scene, width, height);
            }
        }
    }

    /// The color of a cell as a browser names it.
    fn hex(color: Color, default: &str) -> String {
        const BASE: [&str; 16] = [
            "#1d1f21", "#cc6666", "#b5bd68", "#f0c674", "#81a2be", "#b294bb", "#8abeb7", "#c5c8c6",
            "#666666", "#ff6c6b", "#c3e88d", "#ffd866", "#82aaff", "#c792ea", "#89ddff", "#ffffff",
        ];
        let indexed = |n: u8| match n {
            0..16 => BASE[n as usize].to_string(),
            16..232 => {
                let n = n - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * u32::from(v) };
                format!(
                    "#{:02x}{:02x}{:02x}",
                    level(n / 36),
                    level(n / 6 % 6),
                    level(n % 6)
                )
            }
            _ => {
                let gray = 8 + 10 * (u32::from(n) - 232);
                format!("#{gray:02x}{gray:02x}{gray:02x}")
            }
        };
        match color {
            Color::Black => indexed(0),
            Color::Red => indexed(1),
            Color::Green => indexed(2),
            Color::Yellow => indexed(3),
            Color::Blue => indexed(4),
            Color::Magenta => indexed(5),
            Color::Cyan => indexed(6),
            Color::Gray => indexed(7),
            Color::DarkGray => indexed(8),
            Color::LightRed => indexed(9),
            Color::LightGreen => indexed(10),
            Color::LightYellow => indexed(11),
            Color::LightBlue => indexed(12),
            Color::LightMagenta => indexed(13),
            Color::LightCyan => indexed(14),
            Color::White => indexed(15),
            Color::Indexed(n) => indexed(n),
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            Color::Reset => default.to_string(),
        }
    }

    /// The screen as a picture: each run of cells of one style is a
    /// `<text>` of exactly its width, so any monospace font lines up. The
    /// mouse, if it is there, points at a cell.
    fn svg(buffer: &Buffer, mouse: Option<(u16, u16)>) -> String {
        const CELL: f32 = 8.4;
        const LINE: f32 = 18.0;
        const PAD: f32 = 12.0;
        let (ink, paper) = ("#c5c8c6", "#16181d");
        let (columns, lines) = (buffer.area.width, buffer.area.height);
        let (width, height) = (
            f32::from(columns) * CELL + 2.0 * PAD,
            f32::from(lines) * LINE + 2.0 * PAD,
        );
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width:.0} {height:.0}\" \
             font-family=\"'JetBrains Mono', 'DejaVu Sans Mono', 'Liberation Mono', Menlo, Consolas, monospace\" \
             font-size=\"14\">\n<rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"{paper}\"/>\n"
        );
        // The frames are strokes, so that they join whatever the font.
        // So are the marks of what folds: many a font has them tiny.
        let (mut frames, mut marks) = (String::new(), String::new());
        for y in 0..lines {
            for x in 0..columns {
                let (left, top) = (PAD + f32::from(x) * CELL, PAD + f32::from(y) * LINE);
                let (right, bottom) = (left + CELL, top + LINE);
                let (mid, half) = (left + CELL / 2.0, top + LINE / 2.0);
                frames += &match buffer[(x, y)].symbol() {
                    "─" => format!("M{left:.1} {half:.1}H{right:.1}"),
                    "│" => format!("M{mid:.1} {top:.1}V{bottom:.1}"),
                    "┌" => format!("M{mid:.1} {bottom:.1}V{half:.1}H{right:.1}"),
                    "┐" => format!("M{left:.1} {half:.1}H{mid:.1}V{bottom:.1}"),
                    "└" => format!("M{mid:.1} {top:.1}V{half:.1}H{right:.1}"),
                    "┘" => format!("M{left:.1} {half:.1}H{mid:.1}V{top:.1}"),
                    "├" => {
                        format!("M{mid:.1} {top:.1}V{bottom:.1}M{mid:.1} {half:.1}H{right:.1}")
                    }
                    _ => String::new(),
                };
                let mark = match buffer[(x, y)].symbol() {
                    "▸" => "M-3 -4.5L4 0L-3 4.5Z",
                    "▾" => "M-4.5 -3H4.5L0 4Z",
                    _ => continue,
                };
                let reversed = buffer[(x, y)].modifier.contains(Modifier::REVERSED);
                let fill = match hex(buffer[(x, y)].fg, ink) {
                    _ if reversed => paper.to_string(),
                    fg => fg,
                };
                marks += &format!(
                    "<path transform=\"translate({mid:.1} {half:.1})\" fill=\"{fill}\" d=\"{mark}\"/>\n"
                );
            }
        }
        let frame = hex(Color::DarkGray, ink);
        out += &format!("<path d=\"{frames}\" fill=\"none\" stroke=\"{frame}\"/>\n");
        let drawn =
            |symbol: &str| !matches!(symbol, "─" | "│" | "┌" | "┐" | "└" | "┘" | "├" | "▸" | "▾");
        for y in 0..lines {
            let mut x = 0;
            while x < columns {
                let cell = &buffer[(x, y)];
                let style = (cell.fg, cell.bg, cell.modifier);
                let mut run = String::new();
                let start = x;
                while x < columns
                    && (
                        buffer[(x, y)].fg,
                        buffer[(x, y)].bg,
                        buffer[(x, y)].modifier,
                    ) == style
                {
                    let symbol = buffer[(x, y)].symbol();
                    run.push_str(if drawn(symbol) { symbol } else { " " });
                    x += 1;
                }
                let reversed = style.2.contains(Modifier::REVERSED);
                let (mut fg, mut bg) = (hex(style.0, ink), hex(style.1, paper));
                if reversed {
                    (fg, bg) = (bg, fg);
                }
                let (left, cells) = (PAD + f32::from(start) * CELL, f32::from(x - start) * CELL);
                if bg != paper {
                    out += &format!(
                        "<rect x=\"{left:.1}\" y=\"{:.1}\" width=\"{cells:.1}\" height=\"{LINE}\" fill=\"{bg}\"/>\n",
                        PAD + f32::from(y) * LINE
                    );
                }
                if run.trim().is_empty() {
                    continue;
                }
                let mut look = String::new();
                if style.2.contains(Modifier::BOLD) {
                    look += " font-weight=\"bold\"";
                }
                if style.2.contains(Modifier::ITALIC) {
                    look += " font-style=\"italic\"";
                }
                let run = run
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                out += &format!(
                    "<text x=\"{left:.1}\" y=\"{:.1}\" textLength=\"{cells:.1}\" lengthAdjust=\"spacingAndGlyphs\" \
                     xml:space=\"preserve\" fill=\"{fg}\"{look}>{run}</text>\n",
                    PAD + f32::from(y) * LINE + 13.5
                );
            }
        }
        out += &marks;
        if let Some((column, row)) = mouse {
            out += &format!(
                "<path transform=\"translate({:.1} {:.1}) scale(1.5)\" fill=\"#ffffff\" stroke=\"#000000\" \
                 d=\"M0 0V15L4 11.5L6.5 17L9 16L6.5 10.5H11.5Z\"/>\n",
                PAD + (f32::from(column) + 0.5) * CELL,
                PAD + (f32::from(row) + 0.4) * LINE
            );
        }
        out + "</svg>\n"
    }

    /// Someone who reads along in the README's pictures: what `watch`
    /// keeps from one frame to the next, and the frames so far.
    struct Reader {
        posts: Vec<Post>,
        places: Places,
        now: u64,
        /// The topic of the open room.
        topic: String,
        opened: HashMap<String, bool>,
        sizes: Sizes,
        mouse: Option<(u16, u16)>,
        out: std::path::PathBuf,
        frames: usize,
    }

    impl Reader {
        /// The screen as it is now, and what a click on it finds.
        fn look(&mut self) -> (Buffer, Drawn, Vec<Room>) {
            let rooms = counted(&self.posts, &self.places);
            let open = rooms.iter().position(|room| room.topic == self.topic);
            let open = open.unwrap_or(0);
            let newest = rooms[open].threads(&self.posts).pop().unwrap();
            let id = self.posts[newest[0].0].id.clone();
            self.opened.entry(id).or_insert(true);
            // The people as the store would know them: the lead listens,
            // a worker with mail to read is busy.
            let people: Vec<Person> = rooms[open]
                .people(&self.posts)
                .into_iter()
                .map(|name| {
                    let unread = self
                        .posts
                        .iter()
                        .flat_map(|post| &post.copies)
                        .filter(|(mailbox, read)| *mailbox == name && read.is_none())
                        .count();
                    Person {
                        listening: name == "atlas-master" || unread == 0,
                        seen: Some(self.now - 15),
                        unread,
                        gone: String::new(),
                        name,
                    }
                })
                .collect();
            let scene = Scene {
                now: self.now,
                opened: &self.opened,
                sizes: self.sizes,
                ..scene(&self.posts, &rooms, &people, open)
            };
            let (buffer, drawn) = paint(&scene, 118, 46);
            (buffer, drawn, rooms)
        }

        /// The next frame, to be looked at for `wait` hundredths of a
        /// second.
        fn shoot(&mut self, wait: u32) {
            let picture = svg(&self.look().0, self.mouse);
            let name = format!("frame-{:02}-{wait:03}.svg", self.frames);
            std::fs::write(self.out.join(name), picture).unwrap();
            self.frames += 1;
        }

        /// The mouse goes to the first row that has `part`, and clicks.
        fn click(&mut self, part: &str, wait: u32) {
            let (buffer, drawn, rooms) = self.look();
            let screen = text(&buffer);
            let row = screen.iter().position(|row| row.contains(part)).unwrap();
            let column = screen[row].find(part).unwrap();
            let column = cells(&screen[row][..column]) + cells(part) / 2;
            let at = (column as u16, row as u16);
            self.mouse = Some(at);
            self.shoot(70);
            if let Some(first) = drawn.thread_at(at.0, at.1) {
                let open = self.opened.get_mut(&self.posts[first].id).unwrap();
                *open = !*open;
            } else {
                let room = drawn.room_at(at.0, at.1).unwrap();
                self.topic = rooms[room].topic.clone();
            }
            self.shoot(wait);
        }

        /// The mouse takes the border at a place and pulls it.
        fn drag(&mut self, from: (u16, u16), by: (i16, i16), wait: u32) {
            self.mouse = Some(from);
            self.shoot(70);
            let drawn = self.look().1;
            let edge = drawn.edge_at(from.0, from.1).unwrap();
            for step in 1..=8 {
                let (right, down) = (by.0 * step / 8, by.1 * step / 8);
                self.mouse = Some((
                    from.0.saturating_add_signed(right),
                    from.1.saturating_add_signed(down),
                ));
                let grown = if edge == Edge::Side { right } else { -down };
                let size = drawn.sizes[edge as usize].saturating_add_signed(grown);
                self.sizes[edge as usize] = Some(size);
                self.shoot(if step == 8 { wait } else { 8 });
            }
        }
    }

    /// `docs/picture.sh` runs this and makes the README's pictures of
    /// what it writes: `target/pictures/frame-<number>-<wait>.svg`, the
    /// screen as the viewer paints it at each step of a story. Mail goes
    /// between a lead and two workers; then the reader takes the mouse.
    #[test]
    #[ignore = "writes target/pictures/*.svg"]
    fn the_pictures_in_the_readme() {
        let (mut all, places, _) = talk();
        let (lead, auth) = ("atlas-master", "atlas-auth-login");
        // The broadcast is answered as well.
        let mut ack = post(all[11].at + 60, auth, lead, "", true);
        ack.kind = "ack".into();
        ack.re = all[9].id.clone();
        ack.text = vec!["Rebased onto 4be1f02, 212 tests pass.".into()];
        all[11].copies[0].1 = Some(all[11].at + 10);
        all.push(ack);

        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/pictures");
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(&out).unwrap();
        let mut reader = Reader {
            posts: Vec::new(),
            places,
            now: 0,
            topic: String::new(),
            opened: HashMap::new(),
            sizes: Sizes::default(),
            mouse: None,
            out,
            frames: 0,
        };
        for (sent, post) in all.iter().enumerate() {
            // Whoever reads along opens the room that is busy.
            let port = (2..7).contains(&sent);
            reader.topic = if port { "port" } else { "login" }.into();
            let mut unread = post.clone();
            for copy in &mut unread.copies {
                copy.1 = None;
            }
            reader.posts.push(unread);
            reader.now = post.at + 2;
            reader.shoot(70);
            reader.posts[sent] = post.clone();
            reader.now = post.at + 20;
            reader.shoot(35);
        }
        reader.click("▾ 1 reply", 120);
        reader.click("  general", 200);
        reader.drag((39, 20), (-12, 0), 60);
        reader.drag((80, 33), (0, 7), 120);
        reader.click("  login", 100);
        // As `0` leaves it. The last frame is the README's still, too.
        (reader.sizes, reader.mouse) = (Sizes::default(), None);
        reader.shoot(500);
    }
}
