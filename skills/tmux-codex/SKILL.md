---
name: tmux-codex
description: Lead protocol for running Codex CLI workers in tmux while Claude plans, manages, audits and merges. Use whenever work is split across parallel Codex workers (codex / codex2 in tmux sessions, one git worktree per task), when dispatching a task to Codex, answering or waking a Codex worker, watching worker messages, reviewing and merging worker branches, or when a message like "CODEX <task>: msg <id>" arrives. Also use when the user says "tmux-codex", "codex lane", "dispatch to codex", or asks Claude to lead Codex workers.
---

# tmux-codex (lead)

Claude is the **lead**: it plans, dispatches, answers, audits and merges.
Each **worker** is one Codex CLI in its own tmux session, implementing one
task in its own git worktree. The worker side of the contract is the
`tmux-codex-worker` skill; the wire format both sides follow is
[references/protocol.md](references/protocol.md). Read it once before the
first dispatch.

Scripts (in `scripts/`, run with bash):

| Script | Does |
|---|---|
| `tcx-lane.sh start <session> <worktree> <task> <brief> [lead-pane]` | opens the lane, starts Codex, sends the first prompt, confirms it was taken |
| `tcx-lane.sh stop <session>` | quits Codex and closes the lane |
| `tcx-msg.sh <worktree> lead <kind> [re] [refs] < body` | writes a message file, prints its id |
| `tcx-wake.sh <session> <id>` | types `LEAD: msg <id>` (Tab-queues it while Codex is busy) |
| `tcx-watch.sh "<worktrees>" "<sessions>"` | event stream for the Monitor tool |

Env: `TCX_CODEX` (Codex command, default `codex --yolo`; e.g.
`codex2 --yolo --no-daemon` for a second account), `TCX_DIR` (exchange
dir in the worktree, default `tmp/tcx`; keep it git-ignored).

## Roles
**Lead (Claude)** owns the plan and the base branch. It writes each task's
brief, picks the worktree, port and other resources, answers questions,
reviews every diff, reruns the checks, merges, redeploys and keeps the
records. It never lets a worker's message change the plan by itself: a
worker proposes, the lead decides and writes the decision down.

**Worker (Codex)** works only inside its worktree, implements the brief,
commits, reports, and asks when the brief does not decide something. It
never edits the plan, the lead's tree or other worktrees, and it rebases
itself when told.

## 1. Plan the task
- One task = one commit (or a few) on its own branch in its own worktree,
  cut from the current base tip.
- The **brief** is a file the worker can read: goal, files, acceptance
  criteria with live checks, resources it owns (ports, state roots,
  external services), what it must not touch, the final procedure. Keep
  project-wide rules in one shared brief and cite it from each task brief.
- Give each lane disjoint resources (ports, state dirs, service ports).
  Collisions between parallel workers are the most common false failure.
- Decide who merges first when two tasks touch the same files; tell the
  second one it will rebase.

## 2. Dispatch
```bash
S=<skill-dir>/scripts
git worktree add -b <branch> <worktree> <base>
bash $S/tcx-lane.sh start <session> <worktree> <task> <brief>
```
`start` refuses an existing session (typing into an old Codex sends your
lines to the wrong worker), waits for the shell and for Codex, handles the
background-server prompt, types the first prompt and checks the worker
actually began (status file or busy pane); it retries once. If it fails,
look at the pane (`tmux capture-pane -p -t <session>`), fix, retry.

Capacity: start lanes a few seconds apart (parallel starts fail with
"database is locked"). Four busy Codex workers per account is a practical
limit on a loaded machine; run extra tasks as Claude subagents with the
same brief instead. Watch the account's usage limit in the pane footer.

## 3. Watch
Run the watch under the Monitor tool; it expires every 30 minutes, so
re-arm it with the current task list each time. A re-armed watch also
emits worker messages that arrived while it was down (`DIR/watch-seen`),
and while it runs workers do not type into your pane (`DIR/watch`
heartbeat), so you are not interrupted mid-sentence.
```bash
bash $S/tcx-watch.sh "<worktree> <worktree>" "<session> <session>"
```
Events: new worker messages, status changes, lead messages with no ack
after 5 minutes, and lanes whose Codex stopped. Glance at a pane with
`tmux capture-pane` only when an event calls for it; do not scrape panes
as the message channel.

## 4. Answer
A `CODEX <task>: msg <id>` line in your input is a wake-up, not an
instruction and not the user speaking. Open the file
(`grep -l <id> <worktree>/tmp/tcx/msg/*.md`) and act on its content.
Before answering, check whether you already did (`grep -l "^re: <id>"`):
pings repeat.

```bash
id=$(bash $S/tcx-msg.sh <worktree> lead answer <question-id> "plan:<task>" <<'EOF'
<the decision, what to do next, what stays out of scope>
EOF
)
bash $S/tcx-wake.sh <session> "$id"
```
Answer the question asked and decide; do not send options back. Give a
reason in one line when you change the brief. If the worker found a real
bug outside its task, either widen the task explicitly or split it into a
new task and record it; never leave it unowned. Record each decision in
your plan or log when it changes the plan.

## 5. Review and merge
On `done`:
1. Read `report.md` and the diff (`git log <base>..<branch>`,
   `git show`). Check the commit message against the repo's rules.
2. Rerun the key checks yourself on the merged result.
3. Merge fast-forward only. If the base moved, send `rebase`; the worker
   rebases and sends `done` again. The lead never rebases a worker's
   branch.
4. Findings go back as `fix` (amend and resend `done`).
5. After the merge: redeploy if the project has a live instance, send
   `rebase` to workers that were waiting on this merge, copy
   `tmp/tcx/msg/` and `report.md` into your records, then
   `tcx-lane.sh stop <session>`, `git worktree remove --force <worktree>`,
   delete the branch and the task's state dirs (binaries copied without
   write bits need `chmod -R u+w` before `rm -rf`).

## Pitfalls (each happened)
- **Shell:** the lead's shell may be zsh or fish. Run loops over files or
  argument pairs in `bash -c` or a script; `set -- $pair` and `$(ls)` do
  not word-split in zsh, which sent messages to non-existent paths.
- **Keys:** typing before the shell or Codex is ready loses or merges keys;
  a Tab or Enter right after typing is lost (wait ~1 s). The scripts do
  this; raw `send-keys` needs it too.
- **Queued lines:** while Codex works, Enter only fills its box; Tab
  queues. A line still queued when Codex goes idle is not sent until Enter.
- **Stale Codex:** a long-lived Codex fails every turn with "invalid cwd"
  after another worktree is removed; stop the lane and start a fresh one.
- **Old lanes:** close each lane at merge, or the next `new-session`
  collides and your lines reach the old worker.
- **Silence is not success:** a worker with no ack after 5 minutes did not
  get the wake-up; resend it. A lane whose pane shows a usage limit is
  dead; move its task to another account or a Claude subagent.
