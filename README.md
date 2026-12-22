# owlpost

[![ci](https://github.com/ds1sqe/owlpost/actions/workflows/ci.yml/badge.svg)](https://github.com/ds1sqe/owlpost/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/owlpost.svg)](https://crates.io/crates/owlpost)

Two agent sessions on one machine cannot talk to each other. A Claude Code
session in one worktree and a Codex session in another each see their own
terminal and nothing else; what one has to tell the other goes through
you, by copy and paste.

`owl` is a post office for them. Every agent (a Claude Code or Codex CLI
session, a subagent, anything that can run a command) has a mailbox and
watches it itself. Talking is writing into another agent's mailbox: a
direct message to one agent, or a broadcast to many.

The mail needs no server, no database and no MCP: a mailbox is a Maildir,
a message is a file in it, and `owl` is one binary. Built as the mail
alone it has no dependency at all.

And you can read along: `owl view` shows what they say to each other as
chat rooms, one for each repository and topic.

![owl view: a lead and two workers talk, each task in a room of its own. Then a click folds a talk, another opens a room that shows whom a broadcast reached, and two borders are dragged](docs/view.gif)

```bash
owl init                                  # I am <repo>-<worktree>; settings are saved
owl watch                                 # watch my mailbox (Claude Code: under Monitor)

owl send bob question -m "Which port?"    # to one agent
owl send 'reovim-*' -m "master moved"     # to every agent whose name fits
owl send all -m "restart at 15:00"        # to everyone here
owl reply 5f5e57b3 -m "4700."             # answer a message I received
owl inbox -w                              # wait for mail, print it
owl ls                                    # who is here
owl status 5f5e57b3                       # who has read it
owl open                                  # what still waits for a reply

owl view                                  # for you: the mail as chat rooms
owl remote add box                        # and those of another machine with them
```

The letter is the file. A wake-up is only the owl tapping at the window:
it says mail has come, never what it says.

- An agent that listens (`owl watch`, `owl wait` or `owl inbox -w` is
  running) sees its mail itself. Nothing else is needed. A Codex lane
  worker listens through a Stop hook: when it ends a turn, the hook waits
  for mail and hands it over.
- For an agent that is not listening, owl runs the wake-up its record
  names, if any. The mail itself has none: the lanes add-on provides
  them (a marked line typed into a worker's own tmux pane, or `codex
  queue`), and never types into a box a human is typing in.
- owl's users are agents, so a bug or an idea is a letter too:
  `owl send postmaster -m "bug: ..."` (`owl help report`). That box stays
  on your machine; what is wrong with owl itself belongs in this
  repository's [issues](https://github.com/ds1sqe/owlpost/issues).

If owl saves you some copy and paste, a
[star on GitHub](https://github.com/ds1sqe/owlpost) helps: it is how
other people find the project.

## Try it
Two terminals, each in a folder of its own:

```bash
# terminal 1
owl init alice
owl inbox -w                               # waits for mail (100 s), prints it

# terminal 2
owl init bob
owl send alice question -m "Which port?"
owl inbox -w                               # waits for the answer

# terminal 1 has printed:
#   [ bob ][ 0s ago ][ 5f5e57b3 ] question: Which port?
owl reply 5f5e57b3 -m "4700."

# terminal 2 has printed:
#   [ alice ][ 0s ago ][ 14dacf0f ] answer: 4700.
#   re bob: Which port?
owl status 5f5e57b3                        # ... bob -> alice question: read 2026-12-21T07:54:15Z
```
An agent does the same. It loads the skill below, or reads `owl help`.

## Install
```
cargo install owlpost                         # owl, with lanes, viewer and remotes
cargo install owlpost --no-default-features   # only the mail: no dependency at all
```
The viewer and the lanes on macOS are in owl from 0.4.0 on. What is not
on crates.io yet is in the repository:
`cargo install --git https://github.com/ds1sqe/owlpost`

From a checkout: `cargo install --path .` Building needs Rust 1.89 or
newer.

Claude Code skills:
```
/plugin marketplace add ds1sqe/owlpost
/plugin install owlpost@owlpost
```
The path of a checkout does in place of `ds1sqe/owlpost`.

Codex skills, from a checkout (linked into `$CODEX_HOME/skills`, default
`~/.codex/skills`; pass each Codex home you use, e.g. one per account):
```
./install-codex.sh                          # $CODEX_HOME or ~/.codex
./install-codex.sh ~/.codex /path/to/other-codex-home
```
`owl help` lists the commands, `owl help <command>` explains one, and
`owl help names`, `files`, `env`, `report` and `protocol` are the guides.
The lanes have their own: `owl lane help`, with `lead` and `worker`.

## Who am I
After `owl init`, no command needs a name, a path or a variable: owl knows
the agent by its directory (`.owl/config`), and inside tmux by its pane.
A subagent shares both with the session that spawned it, so it takes a
name of its own and says it first: `owl init mgr-a --no-bind`, then
`owl mgr-a inbox -w`.

Names say where an agent works (`owl help names`): a session is
`<repo>-<worktree>`, a lane worker `<repo>-<worktree>-<task>`. owl builds
both when the name is left out. That is also what makes a broadcast to
`'reovim-*'` reach a repository's agents.

## Where it keeps things
Mail is ordinary mail, in the conventional places:

```
~/.local/share/owlpost/<agent>/{tmp,new,cur}/   one Maildir per agent ($XDG_DATA_HOME)
~/.local/state/owlpost/agents/<agent>/          record and heartbeats ($XDG_STATE_HOME)
~/.local/state/owlpost/log/owl.log              what the lanes report: wake-ups, the watchdog
~/.local/state/owlpost/remotes/<name>/          the copy of a remote's mail
```
A message is written in `tmp/`, renamed into `new/`, and moved to `cur/`
when its recipient reads it. Each has `From`, `To`, `Date`, `Message-ID`,
`In-Reply-To` and `Subject` headers, so a Maildir reader opens a mailbox
(the tests read one with Python's `mailbox` module). A message is written
like a commit message: owl puts `kind(task):` before its first line, and
that is its subject. A broadcast is one
message with one id and a copy in each recipient's mailbox.
`--root <dir>` or `$OWL_ROOT` puts mail and state under one folder
instead; agents talk only when they share it. owl makes these folders for
their owner alone (mode 0700); one that is already there keeps its mode.

## Rooms: reading along
`owl view` is for you, not for the agents. It shows the mail in your
terminal as chat rooms and keeps them up to date:

- A room is a repository and a topic. The topic is the task a message is
  about; mail about none is the repository's `general` room. An agent's
  repository is the one its folder is in, else its lead's, else the one
  the agents below it are in. A message is in its sender's; when the
  sender has none, or has agents of several below it, in that of whom
  it was sent to. Where that is as open, the first of them by name says
  where, so a talk stays in one room.
- A quiet room is counted, not listed: one that had no mail for a day,
  unless two of its people are here. `a` lists them all; `o` only the
  rooms where two are online, with who is. In the room of a task one of
  the two has to be a worker that was started for it.
- A post says when it was sent, who wrote to whom, what kind it is and
  whether it was read (`✓`, or `●` for not yet), then its text. Under a
  broadcast are the agents it reached, each with its mark.
- Answers are a tree below what they answer. The talk that goes on is
  open; older ones are folded into one row that says how many answers
  there are and what the newest says. A click unfolds one, `f` all.
- Beside the open room are the people in it, those who are here first:
  who listens now, who has mail unread and when each last listened.
  Below it runs the newest mail, whatever its room.

![The room of a task: its posts with the answers below them, the people in it, and the newest mail of all rooms](docs/view.png)

A click on a room opens it, the wheel scrolls, and a border between two
panes can be dragged; there are keys for all of it (`owl help view`). It
only reads: no message is marked read and nobody is woken. A viewer needs
a library to draw with, so it is a cargo feature (`view`, on by default)
like the lanes.

## Remotes: the mail of another machine
Agents on another machine can be read along with too, from owl 0.8.0 on
both. `box` is a name that `ssh box` understands:

```bash
owl remote add box          # or: owl remote add box me@192.0.2.7
owl view                    # your rooms, and those of box
owl view box                # those of box alone
```

Its repositories are listed as `box: atlas`, its agents as `box/bob`.
`add` connects at once, and when that fails it says what helps: a key for
ssh, or an owl over there. There is no port to open and nothing to keep
running: `owl view` starts `owl serve` there through ssh, and it ends with
the viewer.

A remote is for reading. Nothing changes there and nobody is woken; mail
to `box/bob` is not possible yet. All its mail is copied to this machine,
into a folder for you alone, and `owl remote rm box` deletes that. While
box is away, the rooms stay as they were and the top row says since when.
`owl help remote` has the other kinds of address, and the line that limits
an ssh key to `owl serve`.

## Lanes: a lead and its workers
An add-on (the `lane` cargo feature, on by default). On top of the
mailboxes, a lead can run workers in lanes: one task, one git worktree,
one worker each. The add-on knows the mail; the mail does not know it.

```bash
git worktree add -b feat/x wt/x main
owl lane start wt/x x plans/x.md      # a Codex worker named <repo>-x-x; --kind claude for Claude, --model <name>
owl inbox                             # on each inbox event
owl reply <question-id> -m "Use port 4700."
owl log --task x --full > records/x-messages.md
owl lane stop <name>                  # after the fast-forward merge
```

```
lead (Claude or Codex)                      worker (Codex or Claude)
  owl lane start ───── hello, first prompt ──▶ hello-ack (epoch)
  transport check note ──────────────────────▶ read receipt = proven
  owl reply / send fix, rebase ─── mailbox ──▶ ack, question, done
  inbox event ◀──────────────────────────────
  review, rerun checks, ff-merge ◀─────────── done + report.md
              owl lane super: health, wake again, fallback
```

tmux is optional. Messages need none; a lane runs in its own tmux session
when tmux is installed, and with `--no-tmux` `lane start` prints the
command to run in any terminal. `lane start --trust` accepts the CLI's
"trust this folder?" dialog in the lane's own pane.

What a lane changes on your machine, besides the mail:

- The worktree gets `.owl/` (the worker's config and first prompt), kept
  out of git through the repository's `.git/info/exclude`. Both stay
  when the lane stops.
- A Codex lane gets its Stop hook: one entry in `.codex/hooks.json`, in
  the worktree and in the main checkout, also kept out of git, and that
  hook's trust in the `config.toml` of the Codex home. `owl lane stop`
  takes the worktree's entry back, and the last lane of a repository to
  stop takes back the main checkout's and the trust. A hooks file the
  repository tracks, or one that is not plain JSON, is left alone, and
  a hook Codex does not load is taken out again; the lane then runs
  without one.
- For a Codex lane, `--trust` also records the repository as trusted in
  the Codex home. That stays.
- A watchdog (`owl lane super`) runs in the background while a lane that
  owl started in tmux is active, and exits 300 s after the last one.

The workers run **without permission prompts**, and Codex without its
sandbox, unless you say otherwise: see Security.

## Security
owl trusts everything that runs as you, and nothing else.

- **Mail is not authenticated.** Any program of your user can write into
  any mailbox and sign as any agent (`--as`). Other users are kept out by
  the folders: owl makes mail and state `0700`. A store an older owl
  made, or a folder you made yourself, keeps its mode.
- **A message is a prompt.** An agent acts on what its mail says, a worker
  on its lead's above all. What owl sees to is the form of what it saves
  and of what `owl inbox` prints: control characters are replaced, so a
  body cannot redraw a terminal, and every line after the first is
  quoted, so it cannot pass for another message. `--full` prints the
  whole files, each below a line that starts with `==>`; a line of a
  file whose ASCII signs start so is printed after a `>`, as mbox does
  with `From `.
- **Lane workers run with permission prompts off**: `codex --yolo`, which
  also turns off Codex's sandbox, and
  `claude --dangerously-skip-permissions`, unless `OWL_CODEX` or
  `OWL_CLAUDE` name another command (`owl lane help env`). Such a worker
  does what its brief and its mail say without asking anyone. Start lanes
  only where that is acceptable: a repository of your own, on a machine or
  in a container you can afford to have an agent loose in.
- **`.owl/config` is read from the current folder or the nearest one
  above.** It names the agent and may name the mail's root, so a checkout
  you did not make can carry one. `owl status` says which agent and which
  folders are in effect, and where the name came from.

## Contents
- `src/`: the mail. `store.rs` is the mailbox, `cli.rs` who is calling,
  `main.rs` the commands, `help.rs` what `owl help` prints.
- `src/lane/`: the add-on, behind the `lane` feature: starting and
  stopping workers, a Codex worker's Stop hook (`hook.rs`), wake-ups for
  agents that do not listen (`wake.rs`, `tmux.rs`), the watchdog
  (`sup.rs`) and the Codex server client (`codex.rs`). `main.rs` hands
  `owl lane ...` over to it and knows nothing else of it.
- `src/view/`: the viewer, behind the `view` feature: `rooms.rs` makes
  rooms of the mail, `ui.rs` paints them. The pictures above are not
  recorded: `docs/picture.sh` has a test paint each screen and makes
  `docs/view.png`, `docs/view.gif` and `docs/social-preview.png` of them.
- `src/remote/`: remotes, behind the `remote` feature: `serve.rs` is the
  far end, `link.rs` keeps the copy.
- `skills/owlpost/`: the lead skill (Claude Code and Codex);
  `references/protocol.md` is the wire format (v4).
- `skills/owlpost-worker/`: the worker skill, also built into the
  binary (`owl lane help worker`).
- `tests/run.sh`: checks against temporary state dirs, with a stand-in
  CLI in real tmux sessions.

## Requirements
- Linux or macOS. Both run the checks on every push, with a stand-in for
  the agent CLIs; daily use so far is on Linux.
- git; tmux for lanes that owl starts itself; Codex CLI and/or Claude
  Code; `notify-send` optional (Linux).
- The Codex side of the lanes leans on how the Codex CLI itself behaves:
  its input box and dialogs, `codex queue`, its rollout files, its Stop
  hooks and its app server. It was last measured against Codex 0.177; a
  Codex that changes these needs a newer owl.
- `tests/run.sh` is written for GNU tools. On macOS:
  `brew install coreutils tmux`, with coreutils' `gnubin` first in `PATH`.

Changes are in [CHANGELOG.md](CHANGELOG.md).
