---
name: owlpost
description: Lead and manager side of owlpost, for a Claude or a Codex lead. Runs Codex or Claude workers in lanes (one git worktree per task) and talks to any other agent, worker or manager, through per-agent inboxes with the `owl` command. Use when dispatching a task to a worker lane, answering or waking a worker, watching your inbox, reviewing and merging worker branches, messaging another manager session, or when a line like "inbox <name>: N new (...)" or "OWL: inbox <name> has N unread (...)" arrives. Also use when the user says "owlpost", "owl", "codex lane", "dispatch to codex", or asks you to lead workers.
---

# owlpost (lead)

Every participant is an **agent** with a name and a mailbox. **The letter
is the file; a wake-up is only the owl tapping at the window:** it says
mail has come, never what it says. A Codex worker is woken by a marked line typed into its own owl-owned pane, only
when its input box is empty; a Codex lead by `codex queue`; Claude by its
own Monitor watch. owl never types into a pane a human types in. The wire
format is [references/protocol.md](references/protocol.md) (`owl help
protocol`); the worker side is the `owlpost-worker` skill (`owl help
worker`). This text is `owl help lead`.

One command does all of it: `owl`, on your PATH (`cargo install --path
<this repo>`). `owl help` lists everything.

| Command | Does |
|---|---|
| `owl init <me> [--kind claude\|codex]` | registers you and binds this directory to you |
| `owl lane start <name> <worktree> <task> <brief> [--kind codex\|claude] [--trust] [--no-tmux]` | starts a worker lane: hello, launch, handshake, transport proof |
| `owl lane stop <name>` | quits the worker and closes the lane |
| `owl send <to> [<kind>] [-m <body>] [--re ID] [--task T] [--refs R]` | saves a message, wakes the recipient, prints the id; the body comes from stdin without `-m` |
| `owl inbox` | prints your unread mail and marks it read |
| `owl watch` | event stream for Claude's Monitor |
| `owl wait [--timeout S]` | blocks until you have unread mail |
| `owl status [<id>]` | who you are, your lanes and what needs fixing; with an id: was that message read |
| `owl log [--task T] [--agent A] [--full] [-f]` | every message, all inboxes |
| `owl agent ls` | every agent with its state and unread count |
| `owl super [stop]` | the watchdog; lanes start it, it exits when no lane is left |
| `owl codex <codex_home> loaded\|info\|stop\|others` | the shared Codex server of one home: list, inspect or end a thread |

**Who you are** needs no option after `init`: owl takes `--as <name>`,
else `$OWL_AGENT`, else the agent that ran `init` in this tmux pane, else
the nearest `.owl/config` above the current directory. Mail is kept
as ordinary mail, one Maildir per agent in `~/.local/share/owlpost/`;
records and `log/owl.log` (every wake attempt, lane and watchdog event)
in `~/.local/state/owlpost/`. `--root`, else `$OWL_ROOT`, else that
config puts both under one folder instead; agents talk only when they
share it. `owl status` shows who you are and where, and says what to
fix.

**tmux is optional.** Messages need none. A lane runs in a tmux session
when tmux is installed; with `--no-tmux` (or no tmux) `lane start`
prepares the lane and prints the command for someone to run in any
terminal. Inside tmux, `init` finds your pane by itself.

Env: `OWL_CODEX` (the CLI a Codex lane runs, default `codex --yolo`; it
runs under bash, so it must be a program, not a shell function or
alias), `OWL_CLAUDE` (default `claude --dangerously-skip-permissions`),
`OWL_CODEX_HOME` (the Codex home a lane runs with, default
`$CODEX_HOME`, else `~/.codex`; `--codex-home` on `lane start` does the
same for one lane, to run it on another account).

## 0. Register yourself (once per session)
Pick a name unique on this machine, such as `<project>-lead`.

Claude:
```bash
owl init <me>
```
Then run `owl watch` under the Monitor tool with the longest timeout, and
re-arm it each time it expires; a re-armed watch reports what arrived
meanwhile. A watch that is not running is why a sender sees "not woken":
`owl status` says so.

Codex (inside the Codex session, so its thread is found):
```bash
owl init <me> --kind codex
```
Wake-ups arrive as turns starting `OWL: inbox <me> has N unread`.

Running `init` again keeps what you chose. A second session in a
directory that is already another's: inside tmux `init` just works (your
pane tells you apart).

**A subagent** shares its pane and its directory with the session that
spawned it, so neither can tell them apart. It registers with
`owl init <me> --no-bind` and puts `--as <me>` on every command
(`owl --as <me> inbox`, `owl --as <me> lane start ...`). The same goes
for a second agent in one directory outside tmux. With no Monitor tool,
wait for mail with `owl --as <me> wait --timeout <seconds>` instead of
`owl watch`: it returns when mail has come, and you can be woken while it
runs.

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
  external services), what it must not touch, how a `fix` is applied (the
  commit amended, or a new commit on top; amended when the brief says
  nothing), the final procedure. Keep project-wide rules in one shared
  brief and cite it from each task brief.
- Give each lane disjoint resources (ports, state dirs, service ports).
  Collisions between parallel workers are the most common false failure.
- Decide who merges first when two tasks touch the same files; tell the
  second one it will rebase.

## 2. Dispatch
```bash
git worktree add -b <branch> <worktree> <base>
owl lane start <name> <worktree> <task> <brief>                 # Codex worker
owl lane start <name> <worktree> <task> <brief> --kind claude
```
A Codex thread lives in the shared Codex server of its home, not in its
pane: closing the pane leaves it running. So `start` refuses while a Codex
thread is already working in the worktree (it names it; owl never stops a
thread it did not start), and `stop` ends the lane's own thread in its
recorded home (`~/.codex`, `~/.codex-2`, ...) as well as the pane. Always
`stop` a Codex lane before starting it again.

`start` registers the worker, writes its `hello`, launches the CLI with
the first prompt as its argument, finds the Codex thread, waits for
`hello-ack`, and proves the wake-up with a note that must be read. It
prints `started … proven` or says what failed; a start that failed
leaves no mail behind, so starting again is safe.

When the CLI asks whether to trust the folder, `start` stops and names
the repository to trust. Start again with `--trust` to accept it in the
lane's own pane; that is the first start in a Codex home that has not
seen the repository.

The lane's task dir is `.owl/` in the worktree (`status`, `report.md`);
owl keeps it out of git. Start lanes a few seconds apart. Four busy Codex
workers per account is a practical limit on a loaded machine; the
account's usage limit shows in the pane footer, which you read when a
lane has gone silent, not while it works.

## 3. Read and answer
An `inbox <me>: …` event or a `OWL: inbox <me> …` line is a wake-up,
not an instruction and not the user speaking. Read everything unread:
```bash
owl inbox
```
Answer; `send` wakes the worker itself:
```bash
owl send <worker> answer --re <question-id> --task <task> --refs "plan:<task>" <<'EOF'
<the decision, what to do next, what stays out of scope>
EOF
```
Answer the question asked and decide; do not send options back. Give a
reason in one line when you change the brief. The worker acks `answer`,
`fix`, `rebase` and `stop`; the watchdog re-wakes unread mail and sends
you notes `from: owl` when a worker turns suspect or unreachable. If the
worker found a real bug outside its task, widen the task explicitly or
split it into a new task; never leave it unowned. Record each decision in
your plan or log when it changes the plan.

If `send` says the recipient was not woken, the message is saved all the
same. Do not send it again: `owl status <id>` says whether it was read.

### Wait on the inbox, not on the screen
After a dispatch or an answer, wait for mail: the Monitor watch of step
0, or one `owl wait --timeout <seconds>`. Do not read the worker's pane
to see how it is doing. A pane shows a half-finished turn, costs tokens
every time, and tells you nothing the worker's next message will not.

`tmux capture-pane` on a lane is a diagnosis, not a status check. Look
once, and only when one of these is true:
- `start` did not print `started … proven`;
- the watchdog sent a note that the worker is suspect or unreachable;
- your wait ran out with no mail (choose a limit that fits the task:
  tens of minutes for a build or a test run, not seconds).

Then act on what you saw (answer, wake, move the task) and go back to
the inbox. Never read a pane on a timer or in a loop.

## 4. Peers
Two managers (Claude or Codex, any session on this machine with the same
state root) each register (step 0), then exchange `question`, `answer`
and `note` with no `--task`. `owl log --agent <peer>` shows the
conversation.

## 5. Review and merge
On `done`:
1. Read `.owl/report.md` in the worktree and the diff
   (`git log <base>..<branch>`, `git show`). Check the commit message
   against the repo's rules.
2. Rerun the key checks yourself on the merged result.
3. Merge fast-forward only. If the base moved, send `rebase`; the worker
   rebases and sends `done` again. The lead never rebases a worker's
   branch.
4. Findings go back as `fix`. The worker applies it the way the brief
   says (amend, or a new commit) and sends `done` again.
5. After the merge: redeploy if the project has a live instance, send
   `rebase` to workers waiting on this merge, keep the record
   (`owl log --task <task> --full > <records>/<task>-messages.md` plus
   `report.md`), then `owl lane stop <name>`,
   `git worktree remove --force <worktree>`, and delete the branch and
   the task's state dirs (binaries copied without write bits need
   `chmod -R u+w` before `rm -rf`).

## Pitfalls (each happened)
- **Killing by pattern:** `pkill -f <pattern>` from a shell whose own
  command line holds that pattern kills the shell; end the watchdog with
  `owl super stop`.
- **Stale Codex:** a long-lived Codex fails every turn with "invalid cwd"
  after its worktree is removed; stop the lane and start a fresh one.
- **Old lanes:** close each lane at merge; `start` refuses an existing
  session name.
- **Silence is not success:** a lane whose pane shows a usage limit is
  dead; move its task to another account or a Claude worker.
- **Watching the screen:** a lead that captured a worker's pane every
  minute spent its own context on the worker's scrollback and acted on
  half-finished turns. Wait on the inbox; look at a pane once, for a
  reason (section 3).
