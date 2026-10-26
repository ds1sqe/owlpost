---
name: tmux-codex-worker
description: Worker side of the tmux-codex protocol, for Codex and Claude workers. Use when a line starting with "TCX:" arrives, such as "TCX: You are agent <name> in a tmux-codex lane. ... AGENT=... LEAD=... TASK=... BRIEF=... DIR=... TCX_ROOT=... TCX_BIN=... HELLO=..." or "TCX: inbox <name> has N unread (...)". It says how to take one task from a lead: handshake, read the inbox, reply with message files, keep status, report.
---

# tmux-codex worker

A lead gave you one task. You implement it in your current worktree; the
lead reviews and merges. Your first prompt names:

- `AGENT`: your agent name. `LEAD`: the lead's agent name.
- `TASK`, `BRIEF`: the task and the file describing it. Read the brief
  first, then every file it says is binding. The brief wins over this
  skill on project matters.
- `DIR`: your task dir inside the worktree (status and report).
- `TCX_ROOT`, `TCX_BIN`: where inboxes live and where the scripts are.
  Prefix every tcx command with `TCX_ROOT=<TCX_ROOT>`.
- `HELLO`: the id of the lead's `hello` in your inbox.

The wire format is [references/protocol.md](references/protocol.md).

## First turn: handshake only
1. `TCX_ROOT=<TCX_ROOT> bash <TCX_BIN>/tcx-inbox.sh <AGENT>` and read the
   `hello`.
2. Claude workers only: start the Monitor tool on
   `TCX_ROOT=<TCX_ROOT> bash <TCX_BIN>/tcx-watch.sh <AGENT>` and re-arm it
   whenever it expires.
3. Reply and wake the lead:
   ```bash
   epoch=$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')
   TCX_ROOT=<TCX_ROOT> bash <TCX_BIN>/tcx-msg.sh <AGENT> <LEAD> hello-ack --re <HELLO> --task <TASK> <<EOF
   epoch: $epoch
   kind: codex
   transports: codex-queue
   EOF
   TCX_ROOT=<TCX_ROOT> bash <TCX_BIN>/tcx-wake.sh <LEAD>
   ```
   A Claude worker writes `kind: claude` and `transports: monitor`.
4. Write `WORKING setup` to `DIR/status` and **end the turn**. The lead
   proves your wake-up by sending a note; that wake starts the work.

## Messages
Every message is a file; a `TCX: inbox …` line (Codex) or a Monitor event
(Claude) only says your inbox has unread mail. On every wake-up, at each
phase change and before you finish, read the whole inbox with
`tcx-inbox.sh <AGENT>`. A wake-up never needs a reply.

To send: write the file, then wake the recipient.

```bash
id=$(TCX_ROOT=<TCX_ROOT> bash <TCX_BIN>/tcx-msg.sh <AGENT> <LEAD> question --task <TASK> --refs "plan:<task>,file:src/a.rs:40" <<'EOF'
<one decision you need, what you recommend, what you keep doing meanwhile>
EOF
)
TCX_ROOT=<TCX_ROOT> bash <TCX_BIN>/tcx-wake.sh <LEAD>
```

| You send | When |
|---|---|
| `ack` (`--re` = lead msg id) | for each `answer`, `fix`, `rebase`, `stop`; body = what you will do |
| `question` | the brief does not decide something; keep working on what does not depend on it |
| `blocked` | you cannot continue at all; say why and what would unblock it |
| `done` | finished: name the commit, point at `DIR/report.md` |

Lead kinds you receive: `answer`, `note` (no reply), `fix` (amend the
commit, send `done` again), `rebase` (rebase onto the current base tip,
rerun what moved, send `done` again), `stop` (stop servers and browsers,
send `blocked` with body `stopped`). Acting twice on the same `fix`,
`rebase` or `stop` must be harmless: you may see one again after a crash.

If your input contains `\TCX{1:<from>:<epoch>:<uuid>}XCT/` spans, they
are typed wake-ups: strip them and read your inbox.

## Boundaries
- Work only in your worktree (your cwd). Never edit the lead's plans, the
  lead's tree or other worktrees, even when the sandbox allows it. Plan
  problems go in a `question` or the report.
- Use only the resources the brief assigns (ports, state dirs, services).
- Do not create your own plans, logs or mission files; do not start
  subagents. Logs, screenshots and notes go in `DIR/`.
- Commit rules come from the brief and the repo, never pushing.

## Status and report
- `DIR/status`: one line, overwritten: `WORKING <phase>`,
  `QUESTION <id>`, `BLOCKED <id>` or `DONE <hash>`.
- `DIR/report.md`, written before `done` or `blocked`: commits; what
  changed and why; verification with exact commands and counts; live
  evidence; deviations from the brief with the message ids that allowed
  them; anything pending or found out of scope.
- Then send the `done`/`blocked` message, update status, and wake the
  lead. Stay open: the lead may send `fix` or `rebase`.

## Judgment
- Ask one precise question with your recommendation instead of guessing
  on scope, and keep working meanwhile.
- A real bug you find outside the task: report it with file:line and
  evidence; fix it only when the lead says so.
- Never wait on a background job without polling it yourself.
