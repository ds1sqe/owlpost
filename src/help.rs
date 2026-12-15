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
  send <to> ...      write to one agent, or to many: all, 'reovim-*'
  reply <id> ...     answer a message: to whom, which kind and task follow from it
  inbox [-w]         print my unread mail, oldest first, and mark it read
  wait               block until I have unread mail
  log                every message in every mailbox, oldest first
  status [<id>]      who am I and what needs fixing; with an id: who has read it
  ls [-a]            who is here
  rm <name>          forget an agent and its mail

Lanes: a worker with one task in its own worktree
  lane start ...     start a worker and prove it can be woken
  lane stop <name>   quit the worker and close its lane

Example
  owl init                                  # in ~/proj/master: I am proj-master
  owl send bob question -m \"Which port?\"
  owl inbox -w                              # bob's answer, when it comes
  owl reply 5f5e57b3 -m \"Thanks.\"
  owl send all -m \"The port is 4700.\"       # everyone here

More help
  owl help <command>   options and examples (also: owl <command> --help)
  owl help lead        how to lead workers and talk to other managers
  owl help worker      how to work one task for a lead
  owl help names       how to name agents, lanes and tasks
  owl help files       where mail, state and logs are kept
  owl help env         every environment variable, with its default
  owl help protocol    the message format and the rules
  owl help plumbing    the commands for repairs: super, wake, agent, codex

Who am I: after `owl init`, owl knows. An agent that shares its directory and
pane with others (a subagent) says its name first: `owl mgr-a inbox`.
Exit codes: 0 ok, 1 failed, 2 usage, 3 saved but not woken, 4 no Codex server.";

pub const PLUMBING: &str = "\
Plumbing: commands for looking inside and for repairs. Nobody needs them to
talk; each has its page (`owl help <command>`).

  super [stop]       the watchdog. A lane start launches it and it ends by itself.
  wake <agent>       wake an agent about its unread mail. `send` does this, and
                     the watchdog does it again.
  agent ...          look at or change a registry record: ls, add, set, get, rm,
                     thread
  codex ...          inspect or end threads in a shared Codex server, for example
                     an old lane's thread that still works in a worktree";

pub const FILES: &str = "\
Where owl keeps things

Mail is ordinary mail, one Maildir per agent:
  ~/.local/share/owlpost/<agent>/tmp/   a message while it is being written
  ~/.local/share/owlpost/<agent>/new/   unread
  ~/.local/share/owlpost/<agent>/cur/   read (reading moves the file here)

State and logs:
  ~/.local/state/owlpost/agents/<agent>/agent   the agent's record (kind, wake, lead, ...)
  ~/.local/state/owlpost/agents/<agent>/watch   heartbeat of its `owl watch` or `owl wait`
  ~/.local/state/owlpost/log/owl.log            every wake attempt, lane and watchdog event

$XDG_DATA_HOME moves the mail, $XDG_STATE_HOME the state.

One folder instead: --root <dir>, else $OWL_ROOT, else `root:` in .owl/config.
Mail is then <dir>/mail and state <dir>/state. Agents can talk only when they
share these folders.

Who am I, in this order:
  the name before the command (`owl mgr-a inbox`), or --as <name>
  $OWL_AGENT
  the agent that ran `owl init` in this tmux pane (from this directory or above)
  `agent:` in the nearest .owl/config above the current directory

.owl/ in a directory:
  .owl/config        written by `owl init` (and by `owl lane start` in a worktree)
  .owl/status        a lane worker's one-line status
  .owl/report.md     a lane worker's report
owl adds .owl/ to the repository's .git/info/exclude, so git never shows it.

`owl status` prints the folders in use and who you are.";

pub const NAMES: &str = "\
Names

A name is an address (<name>@owl), a folder and, for a lane, a tmux session.
It is unique on the machine and should say where the agent works:
lowercase letters, digits and dashes.

  a lane worker   <repo>-<worktree>-<task>    reovim-ux-b-r4
  a session       <repo>-<worktree>           reovim-master
  a subagent      <repo>-<role>-<letter>      reovim-mgr-c

owl builds the first two by itself when the name is left out:
  owl lane start <worktree> <task> <brief>    the worker is <repo>-<worktree>-<task>
  owl init                                    I am <repo>-<worktree>
<repo> is the repository's name (from its origin remote, else from its main
checkout) and <worktree> the folder name of the worktree. The shared start
is what makes a broadcast work: `owl send 'reovim-*' ...`.

  a task          short, and unique within the repository: r4, auth, fix-8102
                  It tags every message of the work (`owl log --task <task>`).
  a branch        whatever the repository's rules say; owl does not care.

A name cannot be an owl command (send, ls, ...), `all` or `owl`: a command
would make `owl <name> <command>` unreadable, `all` is everyone, and `owl` is
the watchdog's name.";

pub const ENV: &str = "\
Environment variables (all optional; times are in seconds)

Identity and place
  OWL_AGENT          who I am, when --as is not given
  OWL_ROOT           one folder for mail and state, when --root is not given
  XDG_DATA_HOME      where mail goes without a root   (default ~/.local/share)
  XDG_STATE_HOME     where state and logs go          (default ~/.local/state)

Lanes
  OWL_CODEX          the command a Codex lane runs    (default: codex --yolo)
  OWL_CLAUDE         the command a Claude lane runs   (default: claude --dangerously-skip-permissions)
                     Both run under bash: a program and its arguments, no quotes,
                     no shell function or alias.
  OWL_CODEX_HOME     the Codex home (account) a lane runs with
                     (default $CODEX_HOME, else ~/.codex; same as lane start --codex-home)
  OWL_WAKE           how a Codex lane is woken when it is not listening: tmux
                     (typed into its own pane, the default) or codex-queue

Mail
  OWL_WAIT           how long `owl wait` and `owl inbox -w` block before they return
                     empty-handed (default: what the agent chose with
                     `owl init --wait`, else 100; 0 waits without limit)
  OWL_BODY_WAIT      how long `send` waits for a body on stdin before it gives up (10)
  OWL_TICK           how often `watch` and `wait` look for new mail (1)
  OWL_WAKE_GAP       an unanswered wake-up is not repeated within this time (120)

The watchdog (`owl super`)
  OWL_SUPER_TICK     how often it checks every agent (10)
  OWL_SUSPECT        no sign of life for this long marks an agent `suspect` (30)
  OWL_UNREACHABLE    ... and for this long, `unreachable` (120)
  OWL_REWAKE         unread mail this old gets another wake-up; the delay then
                     doubles: 120, 240, up to 600 (60)
  OWL_JITTER         up to this much random delay on each re-wake, so lanes are
                     not woken in step (10)
  OWL_SUPER_IDLE     it exits after this long with no active lane (300)
  OWL_NOTIFY         1: alerts also go to the desktop through notify-send (off)

owl also reads TMUX and TMUX_PANE (to know its pane), CODEX_HOME and
CLAUDE_CONFIG_DIR (passed on to a lane).";

pub const COMMANDS: [Command; 15] = [
    Command {
        name: "init",
        usage: "owl init [<name>] [--kind claude|codex] [--wake monitor|codex-queue] [--codex-home <dir>] [--wait <seconds>] [--no-bind]",
        detail: "\
Makes you an agent: registers the name, makes its mailbox and writes
.owl/config here, so that no later command in this directory needs your name.
Run it once per session. Running it again keeps what was chosen and changes
only the options you pass.

Then watch your mailbox: `owl watch` under Monitor (Claude Code), or
`owl inbox -w` whenever you are ready for mail.

  <name>                Left out: the name this directory already has, else
                        <repo>-<worktree> (`owl help names`).
  --kind claude|codex   what you are (default claude). It decides how you are woken:
                        claude by your own `owl watch` or `owl wait`, codex by
                        `codex queue`. For codex, run init inside the Codex session,
                        so its thread is found.
  --wake <transport>    choose it yourself: monitor or codex-queue
  --codex-home <dir>    your Codex home (default $CODEX_HOME, else ~/.codex)
  --wait <seconds>      how long your `owl wait` and `owl inbox -w` block (default
                        100). Keep it under the time limit of your shell tool.
  --no-bind             claim neither this directory nor this tmux pane. For a
                        subagent, which shares both with its parent: it then
                        says its name first on every command, `owl <name> inbox`.

Inside tmux your pane is recorded by itself, and a second session in the same
directory is told apart by its pane.

Examples:
  owl init
  owl init api-lead --kind codex --wait 50
  owl init mgr-a --no-bind && owl mgr-a status",
    },
    Command {
        name: "status",
        usage: "owl status [<id>]",
        detail: "\
Without an id: the folders in use, who you are and how owl found that out,
your unread count, whether anything listens for your mail (and what senders
fall back to when nothing does), the lanes you lead, and the watchdog. Each problem comes with the command that fixes it.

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
Saves one message in <to>'s mailbox, then wakes <to>. You must be an agent
yourself (`owl init`), or nobody could answer. The id is printed on
stdout; what happened to the wake-up goes to stderr. Once the message is saved
the command succeeds, even when nobody could be woken: do not send it again,
`owl status <id>` says when it is read.

  <to>           one agent, or many:
                   all          everyone here (`owl ls`), except you
                   'reovim-*'   everyone here whose name fits; * is any run of
                                characters. Quote it, or the shell expands it.
                 A broadcast is one message with one id and a copy in each
                 mailbox; `owl status <id>` shows who has read it.
  <kind>         hello hello-ack question answer fix rebase stop ack done blocked note
                 (default note). answer, ack and hello-ack need --re.
  -m <body>      the body. Without it the body is read from stdin (a heredoc or a
                 pipe); a terminal is refused and a silent stdin times out.
  --re <id>      the message this one answers; the first characters of its id
                 are enough (the eight that `owl inbox` and `owl log` show)
  --task <t>     the task it belongs to. Left out, an answer takes the task of
                 the message it answers, and a lane worker's mail its own task.
  --refs <r>     pointers, comma-separated: plan:auth,file:src/x.rs:12,commit:abc123
  --no-wake      save only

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
        usage: "owl inbox [-w] [--peek]",
        detail: "\
Prints every unread message whole, headers and body, oldest first, and moves
each to cur/ once it is printed. That move is what tells the sender it was read.
Each message starts with a line that holds its short id, the one `owl reply`
takes:
  ==> 5f5e57b3 question from bob

  -w, --wait   with nothing unread, wait for mail first, as `owl wait` does
               (exit 1 when none came in time; run it again)
  --peek       print without marking anything read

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
and never exits. Mail that was already unread at the start is reported too, so
a watch that is started again catches up. The line is only a wake-up: read the
mail with `owl inbox`.

Claude Code: run it under the Monitor tool and start it again when it expires.
While it runs you count as reachable.",
    },
    Command {
        name: "log",
        usage: "owl log [--task <t>] [--agent <a>] [--full] [-f]",
        detail: "\
One line per message:
  <utc> <from> -> <to> <kind> <id8> [<task>] <first line of the body>

  --task <t>    only that task
  --agent <a>   only messages from or to <a>
  --full        whole messages instead of one line each
  -f            keep going and print new messages as they arrive

This is the mail. Wake-ups, lanes and the watchdog write their events to
log/owl.log in the state folder (`owl help files`).

Examples:
  owl log --agent bob
  owl log --task auth --full > records/auth-messages.md",
    },
    Command {
        name: "ls",
        usage: "owl ls [-a]",
        detail: "\
One line per agent: its kind, state, lead, task and unread mail, and when it
last listened (seen=45s, seen=never).

An agent that is gone is left out: a lane that was stopped or has failed, and
an agent that only its own listening wakes, when it has not listened for an
hour. A broadcast reaches exactly the agents listed.

  -a   list those too

Nothing is deleted when an agent goes: its mail stays for `owl log`.
`owl rm <name>` forgets an agent and its mail for good.",
    },
    Command {
        name: "rm",
        usage: "owl rm <name>",
        detail: "\
Forgets an agent for good: its record and its mailbox, mail included. What it
sent to others stays in their mailboxes.

A lane that still runs is refused: `owl lane stop <name>` first. An agent that
is merely gone (a stopped lane, a session that ended) needs no rm: `owl ls`
leaves it out by itself, and its mail stays for `owl log`.",
    },
    Command {
        name: "lane",
        usage: "owl lane start [<name>] <worktree> <task> <brief> [--kind codex|claude] [--trust] [--lead <agent>] [--codex-home <dir>] [--no-tmux]\n       owl lane stop <name>",
        detail: "\
start registers the worker, writes its first letter, launches its CLI in a
tmux session named after it inside <worktree>, waits for the worker's reply
and proves that it can be woken. It prints `started <name> ... proven`, or says
what failed. A start that failed leaves no mail behind; starting again is safe.

  <name>              the worker's name. Left out, it is <repo>-<worktree>-<task>
                      (`owl help names`).
  <task>              a short name for the work, [a-z0-9-]
  <brief>             the file that describes the task, readable from the worktree
  --kind codex|claude which CLI to run (default codex)
  --trust             accept the CLI's \"trust this folder?\" dialog in the lane's
                      own pane (the first start in a Codex home that has not seen
                      the repository)
  --lead <agent>      the worker's lead (default: you)
  --codex-home <dir>  the Codex home to run with, to use another account
  --no-tmux           do not launch anything: print the command for you to run in
                      any terminal, and wait for the worker there. This is also
                      what happens when tmux is not installed.

stop quits the worker, closes its session and ends its Codex thread.

Examples:
  git worktree add -b feat/x wt/x main
  owl lane start wt/x x plans/x.md               # named <repo>-x-x
  owl lane start lane-y wt/y y plans/y.md --kind claude
  owl lane stop lane-y",
    },
    Command {
        name: "super",
        usage: "owl super [stop]",
        detail: "\
Runs until no lane has been active for a while. Every few seconds it checks
each agent from outside: is it alive, does it have mail it was not woken for.
It wakes again with growing pauses, and when no wake-up gets through it writes
a note to the agent's lead. It never types into a pane a human types in.

One runs per state folder; a second one exits at once. Its events are printed
and written to log/owl.log. The timings are in `owl help env`.

  stop   end the running watchdog",
    },
    Command {
        name: "wake",
        usage: "owl wake <agent>",
        detail: "\
An agent that listens (its watch or wait is running) needs no wake-up. One
that does not is woken the way its record says: a marked line typed into its
own owl-owned tmux pane (only when its input box is empty), or `codex queue`.
One wake-up covers all its unread mail; a second one is held back while the
first is still unanswered.

Exit 0: woken, already pending, or nothing unread. Exit 3: the mail is saved
but nothing woke the agent. Exit 1: the transport failed.",
    },
    Command {
        name: "agent",
        usage: "owl agent ls [-a]\n       owl agent add <name> [key=value ...]\n       owl agent set <name> key=value ...\n       owl agent get <name> <key>\n       owl agent rm <name>\n       owl agent thread <cwd> [<since>]",
        detail: "\
The record of each agent: kind, wake, state, owner, pane, tmux, cwd, task,
lead, codex_home, thread, epoch, proven, wait. `owl init` and `owl lane start` write
them; these commands are for looking and for repairs.

  ls       the same as `owl ls`
  add      make an agent (and its mailbox) with these keys
  set      change keys of an existing agent
  get      print one key
  rm       the same as `owl rm`
  thread   the newest Codex thread started in <cwd> (uses $CODEX_HOME)

Examples:
  owl agent ls
  owl agent get lane-x state",
    },
    Command {
        name: "codex",
        usage: "owl codex <codex-home> loaded\n       owl codex <codex-home> info <thread>\n       owl codex <codex-home> stop <thread>\n       owl codex <codex-home> others <cwd> <thread|->",
        detail: "\
A Codex thread lives in the shared server of its Codex home, not in its pane:
closing the pane leaves it running. These commands talk to that server.

  loaded   the ids of the threads it has loaded
  info     <cwd> <parent|-> <status of the last turn> <queued inputs>
  stop     clear the thread's queue, interrupt a running turn, archive it
  others   other top-level threads working in <cwd>, leaving out <thread>

Exit 4 when no server runs for that home.

Examples:
  owl codex ~/.codex loaded
  owl codex ~/.codex others \"$PWD\" -",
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
            let listed = format!("  {}", c.name);
            assert!(
                OVERVIEW.contains(&listed) || PLUMBING.contains(&listed),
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
