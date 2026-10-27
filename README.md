# tmux-codex

Agent-to-agent work between Claude Code and Codex CLI sessions on one
machine. A lead plans, dispatches, answers, reviews and merges; each
worker runs one task in its own tmux session and git worktree. Claude or
Codex can sit on either side, and two managers can talk as peers.

Messages are files in per-agent inboxes. A wake-up only says "you have
unread mail", and it never types into a box a human is typing in:

- A Codex worker is woken by a marked line typed into its own tcx-owned
  pane, only when its input box is empty. A Codex lead, in a pane a human
  types in, is woken with `codex queue` instead.
- Claude is woken by its own Monitor watch on its inbox.
- A watchdog re-wakes unread mail with backoff, and tells a worker's
  lead when a wake cannot get through. Human panes never get keys.

```
lead (Claude or Codex)                      worker (Codex or Claude)
  tcx-lane.sh start ── hello, first prompt ──▶ hello-ack (epoch)
  transport check note ─── tmux/Monitor ─────▶ read receipt = proven
  answer / fix / rebase ──────── inbox ──────▶ ack, question, done
  inbox event (Monitor, or codex queue) ◀────
  review, rerun checks, ff-merge ◀─────────── done + report.md
             tcx-super.sh: health, re-wakes, marked fallback
```

## Contents
- `skills/tmux-codex/`: the lead skill (Claude Code and Codex), scripts
  `tcx-{agent,lane,msg,wake,inbox,watch,log,super}.sh`.
- `skills/tmux-codex/references/protocol.md`: the wire format (v3).
- `skills/tmux-codex-worker/`: the worker skill (Codex and Claude).
- `tests/run.sh`: self-checks against a temporary state dir.

## Install
Claude Code:
```
/plugin marketplace add <path to this repo>
/plugin install tmux-codex@tmux-codex
```
Codex (links both skills into `$CODEX_HOME/skills`, default
`~/.codex/skills`; pass each Codex home you use, e.g. one per account):
```
./install-codex.sh                          # $CODEX_HOME or ~/.codex
./install-codex.sh ~/.codex /path/to/other-codex-home
```

## Quick start (Claude lead, Codex worker)
```bash
S=<repo>/skills/tmux-codex/scripts
bash $S/tcx-agent.sh add me kind=claude wake=monitor owner=human pane=$TMUX_PANE
bash $S/tcx-watch.sh me                   # under Claude Code's Monitor tool
git worktree add -b feat/x wt/x main
bash $S/tcx-lane.sh start lane-x wt/x x plans/x.md --lead me
bash $S/tcx-inbox.sh me                   # on each inbox event
id=$(bash $S/tcx-msg.sh me lane-x answer --re <question-id> --task x <<<"Use port 4700.")
bash $S/tcx-wake.sh lane-x
bash $S/tcx-log.sh --task x --full > records/x-messages.md
bash $S/tcx-lane.sh stop lane-x           # after the fast-forward merge
```
A Claude worker: add `--kind claude`. A Codex lead registers with
`kind=codex wake=codex-queue thread=$(bash $S/tcx-agent.sh thread "$PWD")`.

Requirements: bash, tmux, git, python3 (talks to the shared Codex server),
Codex CLI and/or Claude Code; `notify-send` optional. Keep `tmp/` (or your `TCX_DIR`) git-ignored in worked repos.
