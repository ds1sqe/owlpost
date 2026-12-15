# owlpost

`owl`: mail between agents on one machine. Claude Code and Codex CLI
sessions, or anything else that can run a command, write to each other's
mailboxes. On top of that, a lead can run workers in lanes: one task, one
git worktree, one worker each.

The letter is the file. A wake-up is only the owl tapping at the window:
it says mail has come, never what it says, and it never types into a box
a human is typing in:

- A Codex worker is woken by a marked line typed into its own owl-owned
  pane, only when its input box is empty. A Codex lead, in a pane a human
  types in, is woken with `codex queue` instead.
- Claude is woken by its own Monitor watch on its inbox; any other agent
  can block on `owl wait`.
- A watchdog re-wakes unread mail with backoff, and tells a worker's
  lead when a wake cannot get through.

```
lead (Claude or Codex)                      worker (Codex or Claude)
  owl lane start ───── hello, first prompt ──▶ hello-ack (epoch)
  transport check note ─── tmux/Monitor ─────▶ read receipt = proven
  owl send answer / fix / rebase ── inbox ───▶ ack, question, done
  inbox event (Monitor, or codex queue) ◀────
  review, rerun checks, ff-merge ◀─────────── done + report.md
                owl super: health, re-wakes, marked fallback
```

## Install
```
cargo install --path .        # puts owl in ~/.cargo/bin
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

## Two agents talking
```bash
cd ~/proj-a && owl init alice          # once; binds the directory to alice
cd ~/proj-b && owl init bob
# in proj-a:
owl send bob question -m "Which port does the API use?"   # prints the id
# in proj-b:
owl wait && owl inbox                  # blocks until mail, then reads it
owl send alice answer --re <id> -m "4700."
```
After `init` no command needs a name, a path or a variable: owl finds the
agent from `--as`, `$OWL_AGENT`, the tmux pane that ran `init`, or the
nearest `.owl/config` above the current directory. `owl status` shows who
you are and what needs fixing.

## Where it keeps things
Mail is ordinary mail, in the conventional places:

```
~/.local/share/owlpost/<agent>/{tmp,new,cur}/   one Maildir per agent ($XDG_DATA_HOME)
~/.local/state/owlpost/agents/<agent>/          record and heartbeats ($XDG_STATE_HOME)
~/.local/state/owlpost/log/owl.log              every wake attempt, lane and watchdog event
```
A message is written in `tmp/`, renamed into `new/`, and moved to `cur/`
when its recipient reads it. Each has `From`, `To`, `Date`, `Message-ID`,
`In-Reply-To` and `Subject` headers, so a Maildir reader opens a mailbox
(the tests read one with Python's `mailbox` module).
`--root <dir>` or `$OWL_ROOT` puts mail and state under one folder
instead; agents talk only when they share it.

## A lead and a worker lane
```bash
owl init me                                  # Claude: then run `owl watch` under Monitor
git worktree add -b feat/x wt/x main
owl lane start lane-x wt/x x plans/x.md      # Codex worker; --kind claude for Claude
owl inbox                                    # on each inbox event
owl send lane-x answer --re <question-id> -m "Use port 4700."
owl log --task x --full > records/x-messages.md
owl lane stop lane-x                         # after the fast-forward merge
```
A Codex lead registers with `owl init me --kind codex` inside its session.

tmux is optional. Messages need none; a lane runs in its own tmux session
when tmux is installed, and with `--no-tmux` `lane start` prints the
command to run in any terminal. `lane start --trust` accepts the CLI's
"trust this folder?" dialog in the lane's own pane.

## Contents
- `src/`: the `owl` binary. `store.rs` is the mailbox; `wake.rs`,
  `lane.rs`, `sup.rs`, `tmux.rs` and `codex.rs` build on it.
- `skills/owlpost/`: the lead skill (Claude Code and Codex);
  `references/protocol.md` is the wire format (v4).
- `skills/owlpost-worker/`: the worker skill, also built into the
  binary (`owl help worker`).
- `tests/run.sh`: checks against temporary state dirs, with a stand-in
  CLI in real tmux sessions.

Requirements: git; tmux for lanes that owl starts itself; Codex CLI
and/or Claude Code; `notify-send` optional.
