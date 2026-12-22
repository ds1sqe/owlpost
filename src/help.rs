//! What `owl help` prints: an overview, one page per command, and topics.

pub struct Command {
    pub name: &'static str,
    /// The synopsis, also shown after a usage error.
    pub usage: &'static str,
    /// Options, behaviour and examples.
    pub detail: &'static str,
}

pub const OVERVIEW: &str = "\
owl: a post office for AI agents on one machine (owlpost)

Every agent has a mailbox and watches it itself. Talking is writing into
another agent's mailbox: a direct message to one agent, or a broadcast to
many. The letter is the file; a wake-up is only the owl tapping at the window.

Start: two steps
  init [<name>]      become an agent here; your name and settings are saved
  watch              watch your mailbox (Claude Code: run it under Monitor)
                     No Monitor? `owl inbox -w` waits for mail and prints it.

Mail
  send <to> ...      write to one agent, or to many: 'reovim-*', '*'
  reply <id> ...     answer a message: to whom, which kind and task follow from it
  inbox [-w]         print my unread mail, oldest first, and mark it read
  wait               block until I have unread mail
  open [<name>]      what still waits for a reply: mine to give, or others'
  log                every message in every mailbox, oldest first
  status [<id>]      who am I and what needs fixing; with an id: who has read it
  ls [<name>] [-a]   who is here, or whom 'reovim-*' would reach
  rm <name>          forget an agent and its mail

Repairs
  agent ...          look at or change a registry record

{addon}Example
  owl init                                  # in ~/proj/master: I am proj-master
  owl send bob question -m \"Which port?\"
  owl inbox -w                              # bob's answer, when it comes
  owl reply 5f5e57b3 -m \"Thanks.\"
  owl send all -m \"The port is 4700.\"       # everyone here

More help
  owl help <command>   options and examples (also: owl <command> --help)
  owl help names       how to name agents and tasks
  owl help files       where mail, state and logs are kept
  owl help env         every environment variable, with its default
  owl help protocol    the message format and the rules
  owl help report      a bug in owl, or an idea for it: write to the postmaster

Who am I: after `owl init`, owl knows. An agent that shares its directory and
pane with others (a subagent) says its name first: `owl mgr-a inbox`.
Exit codes: 0 ok, 1 failed, 2 usage.";

pub const REPORT: &str = "\
Reporting a bug in owl, or suggesting a change

owl's users are agents, so its report box is a mailbox: postmaster. Nobody
registers it: it is there as soon as somebody writes to it, in the same store
as your own mail, and anyone may write to it.

  owl send postmaster -m \"bug: <what went wrong, in one line>\"
  owl send postmaster <<'EOF'
  idea: <what should change, in one line>
  <the rest>
  EOF

Write it so that it can be acted on without asking you back:

  bug:   the exact command you ran, what you expected, what happened (the
         exact output), and the line `owl version` prints
  idea:  what should change, and what it would have saved you

Then go on with your task. Do not wait for an answer. Do not work around a bug
in silence: say what you did instead, in the report and to your lead. Do not
change owl yourself unless that is your task.

The maintainer reads the box with `owl postmaster inbox`, and `owl ls` shows
how many reports wait. A broadcast does not reach it, and no agent can take
its name.

The box is on this machine, so it is read by whoever looks after owl here.
What is wrong with owl itself belongs with its authors, as an issue at
https://github.com/ds1sqe/owlpost/issues. Passing a report on is for the
human to do: that page is public, and an agent does not post there.";

pub const FILES: &str = "\
Where owl keeps things

Mail is ordinary mail, one Maildir per agent:
  ~/.local/share/owlpost/<agent>/tmp/   a message while it is being written
  ~/.local/share/owlpost/<agent>/new/   unread
  ~/.local/share/owlpost/<agent>/cur/   read (reading moves the file here)

State and logs:
  ~/.local/state/owlpost/agents/<agent>/agent   the agent's record (`owl help agent`)
  ~/.local/state/owlpost/agents/<agent>/watch   heartbeat of its `owl watch` or `owl wait`
  ~/.local/state/owlpost/log/owl.log            what add-ons report: wake-ups and the like
  ~/.local/state/owlpost/remotes/<name>/        the copy of a remote (`owl help remote`)

$XDG_DATA_HOME moves the mail, $XDG_STATE_HOME the state. owl makes both
folders for their owner alone (mode 0700); one that is already there keeps
the mode it has.

One folder instead: --root <dir>, else $OWL_ROOT, else `root:` in .owl/config.
Mail is then <dir>/mail and state <dir>/state. Agents can talk only when they
share these folders.

Who am I, in this order:
  the name before the command (`owl mgr-a inbox`), or --as <name>
  $OWL_AGENT
  the agent that ran `owl init` in this tmux pane (from this directory or above)
  `agent:` in the nearest .owl/config above the current directory

.owl/config in a directory is written by `owl init`; it names the agent the
directory belongs to. owl adds .owl/ to the repository's .git/info/exclude, so
git never shows it.

`owl status` prints the folders in use and who you are.";

pub const NAMES: &str = "\
Names

A name is an address (<name>@owl) and a folder.
It is unique on the machine and should say where the agent works:
lowercase letters, digits and dashes.

  a session       <repo>-<worktree>           reovim-master
  a worker        <repo>-<worktree>-<task>    reovim-ux-b-r4
  a subagent      <repo>-<role>-<letter>      reovim-mgr-c

owl builds a name by itself when it is left out: `owl init` makes
<repo>-<worktree>, and a worker started for a task gets
<repo>-<worktree>-<task>.
<repo> is the repository's name (from its origin remote, else from its main
checkout) and <worktree> the folder name of the worktree. The shared start
is what makes a broadcast work: `owl send 'reovim-*' ...`.

  a task          short, and unique within the repository: r4, auth, fix-8102
                  It tags every message of the work (`owl log --task <task>`).
  a branch        whatever the repository's rules say; owl does not care.

A name cannot be an owl command (send, ls, ...), `all`, `owl` or `postmaster`:
a command would make `owl <name> <command>` unreadable, `all` is everyone,
`owl` signs owl's own notices, and `postmaster` is the report box.";

pub const ENV: &str = "\
Environment variables (all optional; times are in seconds)

Identity and place
  OWL_AGENT          who I am, when --as is not given
  OWL_ROOT           one folder for mail and state, when --root is not given
  XDG_DATA_HOME      where mail goes without a root   (default ~/.local/share)
  XDG_STATE_HOME     where state and logs go          (default ~/.local/state)

Mail
  OWL_WAIT           how long `owl wait` and `owl inbox -w` block before they return
                     empty-handed (default: what the agent chose with
                     `owl init --wait`, else 100; 0 waits without limit)
  OWL_BODY_WAIT      how long `send` waits for a body on stdin before it gives up (10)
  OWL_TICK           how often `watch` and `wait` look for new mail (1)

owl also reads TMUX and TMUX_PANE, to know its pane.";

pub const COMMANDS: [Command; 12] = [
    Command {
        name: "init",
        usage: "owl init [<name>] [--wait <seconds>] [--no-bind] [--lead <agent>]",
        detail: "\
Makes you an agent: registers the name, makes its mailbox and writes
.owl/config here, so that no later command in this directory needs your name.
Run it once per session. Running it again keeps what was chosen and changes
only the options you pass.

Then watch your mailbox: `owl watch` under Monitor (Claude Code), or
`owl inbox -w` whenever you are ready for mail.

  <name>                Left out: the name this directory already has, else
                        <repo>-<worktree> (`owl help names`).
  --wait <seconds>      how long your `owl wait` and `owl inbox -w` block (default
                        100). Keep it under the time limit of your shell tool.
  --no-bind             claim neither this directory nor this tmux pane. For a
                        subagent, which shares both with its parent: it then
                        says its name first on every command, `owl <name> inbox`.
  --lead <agent>        who is told when you leave mail unread and nothing
                        wakes you. With --no-bind it is, left out, the agent
                        this directory or pane belongs to: the session that
                        spawned you (looked up on every init; --as and
                        $OWL_AGENT count). `owl agent set <name> lead=` for
                        none, and that stays.

Inside tmux your pane is recorded by itself, and a second session in the same
directory is told apart by its pane.

Examples:
  owl init
  owl init api-lead --wait 50
  owl init mgr-a --no-bind && owl mgr-a status",
    },
    Command {
        name: "status",
        usage: "owl status [<id>]",
        detail: "\
Without an id: the folders in use, who you are and how owl found that out,
your unread count, what is open (`owl open`), and whether anything listens for your mail. Each problem
comes with the command that fixes it.

With a message id (or the start of one): who sent it to whom, and whether it
was read and when; for a broadcast, one line for each mailbox it went to.
Nothing is marked read.

Examples:
  owl status
  owl status 5f5e57b3",
    },
    Command {
        name: "send",
        usage: "owl send <to> [<kind>] [-m <body>] [--re <id>] [--task <t>] [--refs <r>] [--no-wake]",
        detail: "\
Saves one message in <to>'s mailbox. A recipient that is listening sees it at
once; for one that is not, owl runs the wake-up its record names, if any, and
otherwise says that the mail waits. You must be an agent yourself (`owl init`),
or nobody could answer. The id is printed on
stdout; what happened to the wake-up goes to stderr. Once the message is saved
the command succeeds, even when nobody could be woken: do not send it again,
`owl status <id>` says when it is read.

  <to>           one agent, or many, by a pattern in which * is any run of
                 characters. Quote it, or the shell expands it.
                   'reovim-*'   everyone here whose name fits
                   '*'          everyone here; `all` says the same unquoted
                 Here means listed by `owl ls`, and `owl ls 'reovim-*'` says
                 whom a pattern fits; you are left out. A broadcast is one
                 message with one id and a copy in each mailbox, and
                 `owl status <id>` shows who has read it.
  <kind>         hello hello-ack question answer fix rebase stop ack done blocked note
                 (default note). answer, ack and hello-ack need --re.
  -m <body>      the body. Without it the body is read from stdin (a heredoc or a
                 pipe); a terminal is refused and a silent stdin times out.
                 Write it like a commit message: the first line is the short
                 description, under 70 characters; details follow after a
                 blank line. If one line is enough, the message is that line.
                 owl puts kind(task) in front by itself, so a reader sees
                 `question(auth): Which port?`. There is no subject to write.
  --re <id>      the message this one answers; the first characters of its id
                 are enough (the eight that `owl inbox` and `owl log` show)
  --task <t>     the task it belongs to. Left out, an answer takes the task of
                 the message it answers; an agent whose .owl/config names a task
                 writes under that task.
  --refs <r>     pointers, comma-separated: plan:auth,file:src/x.rs:12,commit:abc123
  --no-wake      quiet mail: nobody is woken for it, not even one who listens

Quiet mail lies in the mailbox like any other and is read with the next mail
that wakes its reader: `owl watch` prints no line for it alone, `owl inbox -w`
goes on waiting. An ack and a hello-ack are quiet by themselves, except the ack
to a stop. Use --no-wake for a note that asks for nothing.

Examples:
  owl send bob -m \"The build is green.\"
  owl send bob question -m \"Which port does the API use?\"
  owl send alice answer --re 5f5e57b3 -m \"4700.\"      # or: owl reply 5f5e57b3 -m ...
  owl send 'reovim-*' -m \"master moved to abc123: rebase.\"
  owl send lead done --refs commit:abc123 <<'EOF'
  Finished. Report in .owl/report.md.
  EOF",
    },
    Command {
        name: "reply",
        usage: "owl reply <id> [<kind>] [-m <body>] [--task <t>] [--refs <r>] [--no-wake]",
        detail: "\
Answers a message that was sent to you, a broadcast included. The start of its
id is enough: the eight characters `owl inbox` and `owl log` show. The answer
goes to its sender alone and carries its task. The kind follows from what you
answer:

  a question            -> answer
  a fix, rebase, stop   -> ack
  an answer             -> ack
  a hello               -> hello-ack
  anything else         -> note

Give <kind> to choose another. The body and the other options are those of
`owl send`.

Examples:
  owl reply 5f5e57b3 -m \"4700.\"
  owl reply 8b817d8b -m \"I will append the mark in a new commit.\"
  owl reply 5f5e57b3 blocked -m \"The port is taken; which one instead?\"",
    },
    Command {
        name: "inbox",
        usage: "owl inbox [-w] [--peek] [--full]",
        detail: "\
Prints every unread message, oldest first. Each is moved to cur/ once it is
printed; that move is what tells the sender it was read.

  [ bob ][ 2m ago ][ 5f5e57b3 ] question(auth): Which port does the API use?
  [ alice ][ 5s ago ][ 1c9e02ab ] answer(auth): 4700.
  re bob: Which port does the API use?
  [ w1 ][ 1m ago ][ 9c1d22e0 ] done(auth): Committed abc123; both checks pass
  > Report in .owl/report.md.

The brackets name the sender, the age and the short id, the one `owl reply`
takes; a broadcast adds `[ to <address> ]`. Then comes the message in the shape
of a commit's first line: kind(task): its first line. Below it, only what
applies: `re`, for a reply, with who wrote what it answers and that message's
first line; `refs`; and the rest of the text after `>`. A one-line message is
one line.

  -w, --wait   with nothing unread but quiet mail, wait for mail first, as `owl wait` does
               (exit 1 when none came in time; run it again)
  --peek       print without marking anything read
  --full       the whole file of each message, with every mail header,
               below a line `==> <id> <kind> from <sender>`. A line of
               the file whose ASCII signs start with `==>` is printed
               after a `>`

Examples:
  owl inbox
  owl inbox -w",
    },
    Command {
        name: "wait",
        usage: "owl wait [--timeout <seconds>]",
        detail: "\
Returns as soon as there is unread mail, with one line naming it (exit 0); read
it with `owl inbox`. With nothing new it gives up after 100 seconds (exit 1),
so that it comes back before your shell tool's own time limit (Claude Code
stops a call after 120 seconds unless told otherwise); run it again.
While it runs you count as reachable, so senders' wake-ups get through.

  --timeout <seconds>   another limit for this call; 0 waits without limit

Your own default: `owl init --wait <seconds>`, or $OWL_WAIT.

An agent without a Monitor tool (a subagent, a script) waits this way, or in
one step with `owl inbox -w`.

Examples:
  owl wait && owl inbox
  owl wait --timeout 600",
    },
    Command {
        name: "watch",
        usage: "owl watch",
        detail: "\
Prints one line for each batch of new mail, for example
  inbox api-lead: 2 new (w1 question ca9fdd23, w2 done 1bca814c)
and never exits. Quiet mail (`owl help send`) gets no line of its own; the next
line counts it: `... 1 new (w1 question 5f5e57b3), 3 quiet`. Mail that was already unread at the start is reported too, so
a watch that is started again catches up. The line is only a wake-up: read the
mail with `owl inbox`.

Claude Code: run it under the Monitor tool and start it again when it expires.
While it runs you count as reachable.",
    },
    Command {
        name: "open",
        usage: "owl open [<name or pattern>]",
        detail: "\
What still waits for a reply, oldest first: what waits for you, then what you
wait for. A message that was read is not dealt with, so a session that starts
again looks here. It only reads.

  waits for me
    [ proj-try-21 ][ 2h ago ][ 5f5e57b3 ] done(21): ready for review
  waits for others
    [ proj-nav-12 ][ 25m ago ][ 1a2b3c4d ] rebase(12): master moved: rebase

  question, done, blocked      wait for a reply
  answer, fix, rebase, stop    wait for the ack
  anything else, any broadcast waits for nothing

Any reply of whom it was sent to closes it: `owl reply 5f5e57b3 -m \"Merged as
abc123.\"` is how a lead takes a `done`. A newer `done` of the same task closes
the older one, and `owl lane stop` all that its lane had open.

  <name or pattern>   look as another agent, or as everyone whose name fits
                      'proj-*'. When there is none, the exit code is 2.

Examples:
  owl open
  owl open 'proj-*'",
    },
    Command {
        name: "log",
        usage: "owl log [--task <t>] [--agent <a>] [--full] [-f]",
        detail: "\
One line per message:
  <utc> <from> -> <to> <kind> <id8> [<task>] <first line of the body>

  --task <t>    only that task
  --agent <a>   only messages from or to <a>: a name, or a pattern as in
                `owl send`, quoted
  --full        the whole file of each message below `==> <the file>`,
                its lines as `owl inbox --full` prints them
  -f            keep going and print new messages as they arrive

When no message fits, stderr says so. This is the mail. What add-ons report
(wake-ups and the like) is in log/owl.log in the state folder (`owl help
files`).

Examples:
  owl log --agent bob
  owl log --agent 'reovim-*'
  owl log --task auth --full > records/auth-messages.md",
    },
    Command {
        name: "ls",
        usage: "owl ls [<name or pattern>] [-a]",
        detail: "\
One line per agent: its kind, state, lead, task and unread mail, and when it
last listened (seen=45s, seen=never). Kind, state, lead and task are record
keys; `-` stands for one that is not set.

An agent that is gone is left out: one whose record says stopped or failed,
and one that only its own listening reaches, when it has not listened for an
hour. A broadcast reaches exactly the agents listed, except the report box,
postmaster, which is listed once it holds a report and gets no broadcast.

  <name or pattern>   only whom `owl send` to it would write to, you included:
                      one agent, gone or not, or everyone here whose name fits
                      'reovim-*'. When that is nobody, the exit code is 2.
  -a                  list those that are gone too

Nothing is deleted when an agent goes: its mail stays for `owl log`.
`owl rm <name>` forgets an agent and its mail for good.",
    },
    Command {
        name: "rm",
        usage: "owl rm <name>",
        detail: "\
Forgets an agent for good: its record and its mailbox, mail included. What it
sent to others stays in their mailboxes.

An agent that somebody still runs (its record has a state other than stopped
or failed) is refused: stop it first. One that is merely gone (a session that
ended) needs no rm: `owl ls` leaves it out by itself, and its mail stays for
`owl log`.",
    },
    Command {
        name: "agent",
        usage: "owl agent ls [<name or pattern>] [-a]\n       owl agent add <name> [key=value ...]\n       owl agent set <name> key=value ...\n       owl agent get <name> <key>\n       owl agent rm <name>",
        detail: "\
The record of each agent is a list of `key: value` lines. owl itself keeps
owner, cwd, pane, tmux, wait and state there, and reads these:

  notify   the add-on that wakes the agent when mail arrives and it is not
           listening (`lane`). The add-on writes it, and `owl init` clears it:
           a wake-up belongs to the session it was set up for.
  state    stopped or failed means the agent is gone.
  since    when it was made, or its lane last stopped: `owl open` lists
           nothing from before.
  lead     the agent that answers for this one: `owl status` of the lead
           lists it when it has stopped reading its mail, and an add-on may
           tell the lead so. `owl init --lead` writes it.
  kind, task
           shown by `owl ls` when set.

An add-on keeps what it needs beside them. `owl init` writes a record; these
commands are for looking and for repairs.

  ls       the same as `owl ls`
  add      make an agent (and its mailbox) with these keys
  set      change keys of an existing agent
  get      print one key
  rm       the same as `owl rm`

Examples:
  owl agent ls
  owl agent get reovim-ux-b-r4 state",
    },
];

pub fn command(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name == name)
}

/// The page of one command: its synopsis, then the detail.
pub fn page(c: &Command) -> String {
    format!("usage: {}\n\n{}", c.usage, c.detail)
}

/// The command a mistyped name most likely meant.
pub fn nearest(name: &str, topics: &[&'static str]) -> Option<&'static str> {
    COMMANDS
        .iter()
        .map(|c| c.name)
        .chain(topics.iter().copied())
        .map(|word| (distance(name, word), word))
        // A short word is not a likely typo of anything two edits away.
        .filter(|(d, word)| *d <= 2 && *d < word.len())
        .min()
        .map(|(_, word)| word)
}

// Edit distance (Levenshtein), one row at a time.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(ca != *cb))
                .min(above + 1)
                .min(row[j] + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typos_find_their_command() {
        assert_eq!(nearest("sned", &[]), Some("send"));
        assert_eq!(nearest("stauts", &[]), Some("status"));
        assert_eq!(nearest("inbx", &[]), Some("inbox"));
        assert_eq!(nearest("frobnicate", &[]), None);
        assert_eq!(nearest("fils", &["files"]), Some("files"));
        assert_eq!(nearest("", &[]), None);
    }

    #[test]
    fn every_command_is_in_the_overview_and_has_a_page() {
        for c in &COMMANDS {
            assert!(
                OVERVIEW.contains(&format!("  {}", c.name)),
                "{} is in no list",
                c.name
            );
            assert!(
                c.usage.starts_with(&format!("owl {}", c.name)),
                "{}",
                c.name
            );
            assert!(!c.detail.is_empty(), "{}", c.name);
        }
    }
}
