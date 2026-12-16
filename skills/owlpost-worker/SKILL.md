---
name: owlpost-worker
description: Worker side of the owlpost protocol, for Codex and Claude workers. Use when a line starting with "OWL:" arrives, such as "OWL: You are agent <name> in an owlpost lane. ... AGENT=... LEAD=... TASK=... BRIEF=... DIR=... HELLO=..." or "OWL: inbox <name> has N unread (...)". It says how to take one task from a lead: handshake, read the inbox, reply with messages, keep status, report.
---

# owlpost worker

A lead gave you one task. You implement it in your current worktree; the
lead reviews and merges. Your first prompt names:

- `AGENT`: your agent name. `LEAD`: the lead's agent name.
- `TASK`, `BRIEF`: the task and the file describing it. Read the brief
  first, then every file it says is binding. The brief wins over this
  skill on project matters.
- `DIR`: your task dir inside the worktree (status and report).
- `HELLO`: the id of the lead's `hello` in your inbox.

Every command is `owl <command>` with nothing in front: the lane already
told owl who you are (`.owl/config` in your worktree). `owl status` shows
it; if it does not name you, say your name first on each command:
`owl <AGENT> inbox`. The wire format is `owl help protocol`.

## First turn: handshake only
1. `owl inbox` and read the `hello`.
2. Claude workers only: start the Monitor tool on `owl watch` and start
   it again whenever it expires. With no Monitor tool (you are a
   subagent), you listen with `owl inbox -w` instead; see step 4.
3. Reply to the hello; the reply is saved and the lead is woken:
   ```bash
   owl reply <HELLO> <<EOF
   epoch: $(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')
   kind: codex
   transports: tmux
   EOF
   ```
   A Claude worker writes `kind: claude` and `transports: monitor`.
4. Write `WORKING setup` to `DIR/status` and **end the turn**. The lead
   proves your wake-up by sending a note; that wake starts the work.
   A Codex worker usually has a Stop hook (`lane start` says `wake hook
   proven`): ending a turn then runs `owl inbox -w` for you, and mail
   that comes continues the same turn as a prompt starting `OWL: mail
   for <you> came in as you were finishing`. That mail is already read;
   act on it as on any other.
   A subagent cannot be woken once its turn ends, so it does not end the
   turn: it runs `owl inbox -w`, which waits for mail and prints it (run
   it again when it comes back empty). It waits the same way after
   `done`, for a `fix`, `rebase` or `stop`.

## Messages
Every message is a file in your mailbox, written as ordinary mail.
`owl inbox` prints each as one line,
`[ lead ][ 2m ago ][ 5f5e57b3 ] answer(r4): Use port 4700.`: the sender,
the age, the short id (what `owl reply` takes), then kind(task) and the
first line. A reply adds a `re` line with what it answers, pointers come
as `refs`, and the rest of a longer text follows after `>`.
`owl inbox --full` shows the file with every header. A typed `\OWL{1:…}LWO/` line (Codex) or a
Monitor event (Claude) only says your inbox has unread mail; the
Stop hook's prompt (Codex) carries the mail itself. On every
wake-up, at each phase change and before you finish, read the whole
inbox with `owl inbox`. A wake-up never needs a reply.

One command saves a message and wakes the recipient; it prints the
message's id. Your task is added by itself. Write a message like a commit
message: the first line is the short description (your lead reads it as
`done(r4): <that line>`), details after a blank line; one line when one
is enough.

```bash
owl send <LEAD> question --refs "plan:<task>,file:src/a.rs:40" <<'EOF'
<one decision you need, what you recommend, what you keep doing meanwhile>
EOF
owl reply <id> -m "I will append the mark in a new commit."   # the ack
```

`owl reply <id>` answers a message you received: it goes to its sender,
and after an `answer`, `fix`, `rebase` or `stop` it is your `ack`. The
first eight characters of an id are enough. A one-line body can go in
`-m "<text>"` instead of stdin. Without either, `send` and `reply`
refuse; they do not wait.

A message marked `[ to all ]` or with a pattern (`[ to reovim-* ]`) went to
many agents. Read it; it needs no `ack` unless it tells you to do
something.

If `send` says the recipient was not woken, the message is saved all the
same: do not send it again. `owl status <id>` says whether it was read,
and the watchdog wakes the recipient again.

| You send | When |
|---|---|
| `ack` (`owl reply <id>`) | for each `answer`, `fix`, `rebase`, `stop`, before you start on it; body = what you will do |
| `question` | the brief does not decide something; keep working on what does not depend on it |
| `blocked` | you cannot continue at all; say why and what would unblock it |
| `done` | finished: name the commit, point at `DIR/report.md` |

Lead kinds you receive: `answer`, `note` (no reply), `fix` (apply it the
way the brief says, as an amended commit or as a new commit on top; when
the brief says nothing, amend; then send `done` again), `rebase` (rebase
onto the current base tip, rerun what moved, send `done` again), `stop`
(stop servers and browsers, send `blocked` with body `stopped`). Acting
twice on the same `fix`, `rebase` or `stop` must be harmless: you may see
one again after a crash.

If your input contains `\OWL{1:<from>:<epoch>:<uuid>}LWO/` spans, they
are typed wake-ups: strip them and read your inbox.

## Boundaries
- Work only in your worktree (your cwd). Never edit the lead's plans, the
  lead's tree or other worktrees, even when the sandbox allows it. Plan
  problems go in a `question` or the report.
- Use only the resources the brief assigns (ports, state dirs, services).
- Do not create your own plans, logs or mission files; do not start
  subagents. Logs, screenshots and notes go in `DIR/`.
- Commit rules come from the brief and the repo, never pushing. `DIR/` is
  kept out of git for you; do not add it.

## Status and report
- `DIR/status`: one line, overwritten: `WORKING <phase>`,
  `QUESTION <id>`, `BLOCKED <id>` or `DONE <hash>`.
- `DIR/report.md`, written before `done` or `blocked`: commits; what
  changed and why; verification with exact commands and counts; live
  evidence; deviations from the brief with the message ids that allowed
  them; anything pending or found out of scope. Write it with your file
  tool, or with a quoted heredoc (`<<'EOF'`): an unquoted one eats every
  backtick and `$`. Read it back before you send `done`; the lead reads
  it as soon as `done` arrives.
- Then send the `done`/`blocked` message and update status. Stay open:
  the lead may send `fix` or `rebase`.

## Judgment
- Ask one precise question with your recommendation instead of guessing
  on scope, and keep working meanwhile.
- A real bug you find outside the task: report it with file:line and
  evidence; fix it only when the lead says so.
- Never wait on a background job without polling it yourself.
- A bug in owl itself, or an idea for it: `owl send postmaster -m
  "bug: ..."` (`owl help report` says what to put in it), tell your lead
  what you did instead, and go on. Do not work around it in silence.
