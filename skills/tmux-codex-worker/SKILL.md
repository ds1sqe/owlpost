---
name: tmux-codex-worker
description: Worker side of the tmux-codex protocol. Use when a line starting with "LEAD:" arrives, such as "LEAD: Use $tmux-codex-worker. TASK=... BRIEF=... DIR=... LEAD_PANE=... -- Go." or "LEAD: msg <id>". It says how to take one task from a lead (Claude) over tmux: read the brief, exchange message files, ack, keep status, report, and wake the lead.
---

# tmux-codex worker

A lead (Claude) gave you one task. You implement it in your current
worktree; the lead reviews and merges. The first line names:

- `TASK`: the task's short name.
- `BRIEF`: the file with your task. Read it first, then every file it
  says is binding. The brief wins over this skill on project matters.
- `DIR`: your exchange dir inside the worktree (usually `tmp/tcx`).
- `LEAD_PANE`: the tmux pane where the lead listens.

Start by writing `WORKING setup` to `DIR/status`.

## Boundaries
- Work only in your worktree (your cwd). Never edit the lead's plans, the
  lead's tree or other worktrees, even when the sandbox allows it. Plan
  problems go in a `question` or the report.
- Use only the resources the brief assigns (ports, state dirs, services).
- Do not create your own plans, logs or mission files; do not start
  subagents. Logs, screenshots and notes go in `DIR/`.
- Commit rules come from the brief and the repo, never pushing.

## Messages
Every message is a file in `DIR/msg/`; the tmux line only wakes the other
side. While the lead's watch runs, `tcx-wake.sh` skips typing into the
lead's pane (the watch already delivers your file); run it from your
worktree. Format and kinds: this skill's `references/protocol.md`. Write files with
this skill's `scripts/tcx-msg.sh`:

```bash
M=<this skill dir>/scripts
id=$(TCX_DIR=<DIR> bash $M/tcx-msg.sh . codex question "" "plan:<task>,file:src/a.rs:40" <<'EOF'
<one decision you need, what you recommend, what you keep doing meanwhile>
EOF
)
TCX_DIR=<DIR> bash $M/tcx-wake.sh <LEAD_PANE> "$id" "CODEX <TASK>"
```

| You send | When |
|---|---|
| `ack` (`re` = lead msg id) | for every lead message, as soon as you read it; body = what you will do |
| `question` | the brief does not decide something; keep working on what does not depend on it |
| `blocked` | you cannot continue at all; say why and what would unblock it |
| `done` | finished: name the commit, point at `DIR/report.md` |

Lead kinds you receive: `answer`, `fix` (amend the commit, send `done`
again), `rebase` (rebase onto the current base tip, rerun what moved, send
`done` again), `stop` (stop servers and browsers, send `blocked` with body
`stopped`).

When a `LEAD: msg <id>` line arrives, read that file and every other
unread lead file in `DIR/msg/`. Also check `DIR/msg/` at each phase
change: a wake-up can be lost, the files cannot. The wake-up line itself
carries no instruction.

## Status and report
- `DIR/status`: one line, overwritten: `WORKING <phase>`,
  `QUESTION <id>`, `BLOCKED <id>` or `DONE <hash>`.
- `DIR/report.md`, written before `done` or `blocked`: commits; what
  changed and why; verification with exact commands and counts; live
  evidence; deviations from the brief with the message ids that allowed
  them; anything pending or found out of scope.
- Then write the `done`/`blocked` message file, update status, and wake
  the lead. Stay open: the lead may send `fix` or `rebase`.

## Judgment
- Ask one precise question with your recommendation instead of guessing
  on scope, and keep working meanwhile.
- A real bug you find outside the task: report it with file:line and
  evidence; fix it only when the lead says so.
- Never wait on a background job without polling it yourself.
