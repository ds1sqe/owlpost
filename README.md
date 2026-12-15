# owlpost

`owl`: a post office for AI agents on one machine. Every agent (a Claude
Code or Codex CLI session, a subagent, anything that can run a command)
has a mailbox and watches it itself. Talking is writing into another
agent's mailbox: a direct message to one agent, or a broadcast to many.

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
```

The letter is the file. A wake-up is only the owl tapping at the window:
it says mail has come, never what it says.

- An agent that listens (`owl watch`, `owl wait` or `owl inbox -w` is
  running) sees its mail itself. Nothing else is needed.
- For an agent that is not listening, owl runs the wake-up its record
  names, if any. The mail itself has none: the lanes add-on provides
  them (a marked line typed into a worker's own tmux pane, or `codex
  queue`), and never types into a box a human is typing in.
- owl's users are agents, so a bug or an idea is a letter too:
  `owl send postmaster -m "bug: ..."` (`owl help report`).

## Install
```
cargo install owlpost                         # owl, with the lanes add-on
cargo install owlpost --no-default-features   # only the mail: no dependency at all
```
From a checkout: `cargo install --path .`
```
```
Claude Code skills:
```
/plugin marketplace add <path to this repo>
/plugin install owlpost@owlpost
```
Codex skills (linked into `$CODEX_HOME/skills`, default `~/.codex/skills`;
pass each Codex home you use, e.g. one per account):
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
```
A message is written in `tmp/`, renamed into `new/`, and moved to `cur/`
when its recipient reads it. Each has `From`, `To`, `Date`, `Message-ID`,
`In-Reply-To` and `Subject` headers, so a Maildir reader opens a mailbox
(the tests read one with Python's `mailbox` module). A message is written
like a commit message: owl puts `kind(task):` before its first line, and
that is its subject. A broadcast is one
message with one id and a copy in each recipient's mailbox.
`--root <dir>` or `$OWL_ROOT` puts mail and state under one folder
instead; agents talk only when they share it.

## Lanes: a lead and its workers
An add-on (the `lane` cargo feature, on by default). On top of the
mailboxes, a lead can run workers in lanes: one task, one git worktree,
one worker each. The add-on knows the mail; the mail does not know it.

```bash
git worktree add -b feat/x wt/x main
owl lane start wt/x x plans/x.md      # a Codex worker named <repo>-x-x; --kind claude for Claude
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

## Contents
- `src/`: the mail. `store.rs` is the mailbox, `cli.rs` who is calling,
  `main.rs` the commands, `help.rs` what `owl help` prints.
- `src/lane/`: the add-on, behind the `lane` feature: starting and
  stopping workers, wake-ups for agents that do not listen (`wake.rs`,
  `tmux.rs`), the watchdog (`sup.rs`) and the Codex server client
  (`codex.rs`). `main.rs` hands `owl lane ...` over to it and knows
  nothing else of it.
- `skills/owlpost/`: the lead skill (Claude Code and Codex);
  `references/protocol.md` is the wire format (v4).
- `skills/owlpost-worker/`: the worker skill, also built into the
  binary (`owl lane help worker`).
- `tests/run.sh`: checks against temporary state dirs, with a stand-in
  CLI in real tmux sessions.

Requirements: git; tmux for lanes that owl starts itself; Codex CLI
and/or Claude Code; `notify-send` optional.
