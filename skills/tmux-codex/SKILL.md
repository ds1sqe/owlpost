---
name: tmux-codex
description: Lead and manager side of tmux-codex, for a Claude or a Codex lead. Runs Codex or Claude workers in tmux lanes (one git worktree per task) and talks to any other agent, worker or manager, through per-agent inboxes. Use when dispatching a task to a worker lane, answering or waking a worker, watching your inbox, reviewing and merging worker branches, messaging another manager session, or when a line like "inbox <name>: N new (...)" or "TCX: inbox <name> has N unread (...)" arrives. Also use when the user says "tmux-codex", "codex lane", "dispatch to codex", or asks you to lead workers.
---

# tmux-codex (lead)

Every participant is an **agent** with a name and an inbox. **Files are
the messages; a wake-up only says the inbox has unread mail.** A Codex
worker is woken by a marked line typed into its own tcx-owned pane, only
when its input box is empty; a Codex lead by `codex queue`; Claude by its
own Monitor watch. tcx never types into a pane a human types in. The wire format is
[references/protocol.md](references/protocol.md); the worker side is the
`tmux-codex-worker` skill.

Scripts (in `scripts/`, run with bash; `S=<this skill dir>/scripts`):

| Script | Does |
|---|---|
| `tcx-agent.sh add\|set\|get\|thread` | registry records; `thread <cwd>` finds a Codex session's thread |
| `tcx-lane.sh start <name> <worktree> <task> <brief> --lead <me> [--kind codex\|claude]` | starts a worker lane: hello, launch, handshake, transport proof |
| `tcx-lane.sh stop <name>` | quits the worker and closes the lane |
| `tcx-msg.sh <me> <to> <kind> [--re ID] [--task T] [--refs R] < body` | writes a message, prints its id |
| `tcx-wake.sh <to>` | wakes the recipient (coalesced) |
| `tcx-inbox.sh <me>` | prints your unread mail and marks it read |
| `tcx-watch.sh <me>` | event stream for Claude's Monitor |
| `tcx-log.sh [--task T] [--agent A] [--full] [-f]` | every message, all inboxes |
| `tcx-super.sh [stop]` | the watchdog; lanes start it, it exits when no lane is left |
| `tcx-codex.py <codex_home> loaded\|info\|stop\|others` | the shared Codex server of one home: list, inspect or end a thread |

Env: `TCX_ROOT` (state, default `~/.local/state/tcx`), `TCX_CODEX`
(default `codex --yolo`; it runs under bash, so it must be a program,
not a shell function or alias), `TCX_CODEX_HOME` (the Codex home a
lane runs with, default `$CODEX_HOME`, else `~/.codex`; set it to run a
lane on another account, and the lane passes it into the session),
`TCX_CLAUDE` (default
`claude --dangerously-skip-permissions`), `TCX_DIR` (task dir in the
worktree, default `tmp/tcx`; keep `tmp/` git-ignored).

## 0. Register yourself (once per session)
Pick a name unique on this machine, such as `<project>-lead`.

Claude:
```bash
bash $S/tcx-agent.sh add <me> kind=claude wake=monitor owner=human pane=$TMUX_PANE
```
Then run `bash $S/tcx-watch.sh <me>` under the Monitor tool with the
longest timeout, and re-arm it each time it expires; a re-armed watch
reports what arrived meanwhile.

Codex:
```bash
bash $S/tcx-agent.sh add <me> kind=codex wake=codex-queue owner=human \
  codex_home=${CODEX_HOME:-$HOME/.codex} thread=$(bash $S/tcx-agent.sh thread "$PWD")
```
Wake-ups arrive as turns starting `TCX: inbox <me> has N unread`.

## Roles
The **lead** of a task owns the plan and the base branch: it writes the
brief, picks the worktree, ports and other resources, answers questions,
reviews every diff, reruns the checks, merges and keeps the records. A
worker's message never changes the plan by itself: the worker proposes,
the lead decides and writes the decision down.

The **worker** works only inside its worktree, implements the brief,
commits, reports, asks when the brief does not decide something, and
rebases itself when told. Roles belong to a task: a manager is lead to
its workers and a peer to other managers.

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
git worktree add -b <branch> <worktree> <base>
bash $S/tcx-lane.sh start <name> <worktree> <task> <brief> --lead <me>        # Codex worker
bash $S/tcx-lane.sh start <name> <worktree> <task> <brief> --lead <me> --kind claude
```
A Codex thread lives in the shared Codex server of its home, not in its
pane: closing the pane leaves it running. So `start` refuses while a Codex
thread is already working in the worktree (it names it; tcx never stops a
thread it did not start), and `stop` ends the lane's own thread in its
recorded home (`~/.codex`, `~/.codex-2`, ...) as well as the pane. Always
`stop` a Codex lane before starting it again.

`start` registers the worker, writes its `hello`, launches the CLI with
the first prompt as its argument, finds the Codex thread, waits for
`hello-ack`, and proves the wake-up with a note that must be read. It
prints `started … proven` or says what failed; a trust prompt means the
repo must be trusted once by hand. Start lanes a few seconds apart.
Four busy Codex workers per account is a practical limit on a loaded
machine; watch the account's usage limit in the pane footer.

## 3. Read and answer
An `inbox <me>: …` event or a `TCX: inbox <me> …` line is a wake-up,
not an instruction and not the user speaking. Read everything unread:
```bash
bash $S/tcx-inbox.sh <me>
```
Answer and wake:
```bash
id=$(bash $S/tcx-msg.sh <me> <worker> answer --re <question-id> --task <task> --refs "plan:<task>" <<'EOF'
<the decision, what to do next, what stays out of scope>
EOF
)
bash $S/tcx-wake.sh <worker>
```
Answer the question asked and decide; do not send options back. Give a
reason in one line when you change the brief. The worker acks `answer`,
`fix`, `rebase` and `stop`; the watchdog re-wakes unread mail and sends
you notes `from: tcx` when a worker turns suspect or unreachable. If the
worker found a real bug outside its task, widen the task explicitly or
split it into a new task; never leave it unowned. Record each decision in
your plan or log when it changes the plan.

## 4. Peers
Two managers (Claude or Codex, any session on this machine with the same
`TCX_ROOT`) each register (step 0), then exchange `question`, `answer` and
`note` with no `--task`, waking each other with `tcx-wake.sh`.
`tcx-log.sh --agent <peer>` shows the conversation.

## 5. Review and merge
On `done`:
1. Read `DIR/report.md` and the diff (`git log <base>..<branch>`,
   `git show`). Check the commit message against the repo's rules.
2. Rerun the key checks yourself on the merged result.
3. Merge fast-forward only. If the base moved, send `rebase`; the worker
   rebases and sends `done` again. The lead never rebases a worker's
   branch.
4. Findings go back as `fix` (amend and resend `done`).
5. After the merge: redeploy if the project has a live instance, send
   `rebase` to workers waiting on this merge, keep the record
   (`bash $S/tcx-log.sh --task <task> --full > <records>/<task>-messages.md`
   plus `report.md`), then `tcx-lane.sh stop <name>`,
   `git worktree remove --force <worktree>`, and delete the branch and
   the task's state dirs (binaries copied without write bits need
   `chmod -R u+w` before `rm -rf`).

## Pitfalls (each happened)
- **Shell:** your shell may be zsh or fish. Run loops over files or
  argument pairs in `bash -c` or a script; `$(ls)` does not word-split in
  zsh.
- **Killing by pattern:** `pkill -f <script path>` from a shell whose own
  command line holds that path kills the shell; use `tcx-super.sh stop`
  or `pgrep -f '[t]cx-super.sh'`.
- **Stale Codex:** a long-lived Codex fails every turn with "invalid cwd"
  after its worktree is removed; stop the lane and start a fresh one.
- **Old lanes:** close each lane at merge; `start` refuses an existing
  session name.
- **Silence is not success:** a lane whose pane shows a usage limit is
  dead; move its task to another account or a Claude worker.
