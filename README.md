# tmux-codex

Claude leads, Codex works. Claude plans, dispatches, answers, audits and
merges; each Codex CLI runs one task in its own tmux session and git
worktree. Messages are files; tmux only wakes the other side, so a lost
keystroke loses nothing.

```
Claude (lead)                         Codex (worker, one per task)
  plan + brief ──tcx-lane.sh start──▶ reads brief, works in its worktree
  answer/fix/rebase ─ tmp/tcx/msg/ ─▶ ack, question, done (files)
  "LEAD: msg <id>"  ── tcx-wake.sh ─▶ reads the file
  Monitor(tcx-watch.sh) ◀── files ─── "CODEX <task>: msg <id>" ping
  review, rerun checks, ff-merge ◀─── done + report.md
```

## Contents
- `skills/tmux-codex/`: the lead skill (Claude Code): workflow, pitfalls,
  and scripts `tcx-lane.sh`, `tcx-msg.sh`, `tcx-wake.sh`, `tcx-watch.sh`.
- `skills/tmux-codex/references/protocol.md`: the wire format both sides
  follow.
- `skills/tmux-codex-worker/`: the worker skill (Codex), with links to the
  shared protocol and scripts.

## Install
Claude Code:
```
/plugin marketplace add ~/proj/tmux-codex
/plugin install tmux-codex@tmux-codex
```
Codex (links the worker skill into `~/.codex/skills` and `~/.codex-2/skills`):
```
./install-codex.sh
```

## Quick start (lead)
```bash
S=<plugin>/skills/tmux-codex/scripts
git worktree add -b feat/x wt/x main
TCX_CODEX="codex --yolo" bash $S/tcx-lane.sh start lane-1 wt/x x plans/x.md
bash $S/tcx-watch.sh "wt/x" "lane-1"      # under Claude Code's Monitor tool
id=$(bash $S/tcx-msg.sh wt/x lead answer <question-id> <<<"Use port 4700.")
bash $S/tcx-wake.sh lane-1 "$id"
bash $S/tcx-lane.sh stop lane-1           # after the fast-forward merge
```

Requirements: bash, tmux, git, Codex CLI. Keep `tmp/` (or your `TCX_DIR`)
git-ignored in worked repos.
