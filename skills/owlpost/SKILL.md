---
name: owlpost
description: Lead and manager side of owlpost, for a Claude or a Codex lead. Runs Codex or Claude workers in lanes (one git worktree per task) and talks to any other agent, worker or manager, through per-agent inboxes with the `owl` command. Use when dispatching a task to a worker lane, answering or waking a worker, watching your inbox, reviewing and merging worker branches, messaging another manager session, or when a line like "inbox <name>: N new (...)" or "OWL: inbox <name> has N unread (...)" arrives. Also use when the user says "owlpost", "owl", "codex lane", "dispatch to codex", or asks you to lead workers.
---

# owlpost (lead)

owlpost is a post office for agents on one machine. Every participant is an
**agent** with a name and a **mailbox**. An agent watches its own mailbox,
and everything it says to another agent is a message in that agent's
mailbox: to one agent, or to many at once. **The letter is the file; a
wake-up is only the owl tapping at the window:** it says mail has come,
never what it says.

An agent that listens (its `owl watch` or `owl wait` is running) needs no
wake-up. Only for one that does not listen is there a fallback, and it
belongs to the lanes, not to the mail: a marked line typed into a lane
worker's own tmux pane, or `codex queue` for a Codex session. owl never
types into a pane a human types in.

`owl` is the mail. Workers in lanes are an add-on to it, `owl lane ...`,
and this text is its lead guide (`owl lane help lead`); the worker's is the
`owlpost-worker` skill (`owl lane help worker`). The wire format is
[references/protocol.md](references/protocol.md) (`owl help protocol`).
`owl help` and `owl lane help` list the commands, and `owl help <command>`
or `owl lane help <command>` explains one.

| Command | Does |
|---|---|
| `owl init [<name>]` | makes you an agent here; your name and settings are saved |
| `owl watch` | watches your mailbox: one line per batch of new mail (Claude: under Monitor) |
| `owl inbox [-w]` | prints your unread mail and marks it read; `-w` waits for mail first |
| `owl send <to> [<kind>] -m <body>` | writes to one agent, or to many: `all`, `'reovim-*'` |
| `owl reply <id> -m <body>` | answers a message; to whom, which kind and task follow from it |
| `owl status [<id>]` | who you are and what needs fixing; with an id: who has read it |
| `owl ls [<name or pattern>] [-a]` | who is here; whom `'reovim-*'` would reach |
| `owl rm <name>` | forgets an agent and its mail for good |
| `owl open [<name or pattern>]` | what still waits for a reply: yours to give, and others' |
| `owl log [--task T] [--agent A] [--full] [-f]` | every message, all mailboxes |
| `owl lane start [<name>] <worktree> <task> <brief> [--kind codex\|claude] [--model <name>] [--trust]` | starts a worker lane and proves it can be woken |
| `owl lane stop <name>` | quits the worker and closes the lane |
| `owl lane ls` | the lanes you lead, and the watchdog |

An id may be shortened to the eight characters that listings show. The
body comes from stdin when `-m` is left out.

## 0. Join (once per session)
```bash
owl init          # I am <repo>-<worktree>; or: owl init <name>
```
Then watch your mailbox. Claude Code: run `owl watch` under the Monitor
tool with the longest timeout, and start it again each time it expires; a
watch that starts again reports what arrived meanwhile. `owl status` says
whether anything listens for you, and how much is open: after a restart or
a compacted context, `owl open` lists what you read but did not answer.

Codex (inside the Codex session, so its thread is found):
```bash
owl init && owl lane attach
```
`attach` records how to reach the session, so that mail which finds it not
listening wakes it: such a turn starts `OWL: inbox <me> has N unread`. Run
it after every `owl init`: init belongs to a new session and drops the
wake-up of the one before.

After `init`, no command needs your name: owl knows you by this
directory, and inside tmux by your pane. Names follow one pattern (`owl
help names`): a session is `<repo>-<worktree>`, a lane worker
`<repo>-<worktree>-<task>`.

**A subagent** shares its directory and its pane with the session that
spawned it, and nothing else tells the two apart. So it takes a name of
its own and says it first on every command:
```bash
owl init reovim-mgr-a --no-bind
owl reovim-mgr-a inbox -w        # wait for mail, print it
owl reovim-mgr-a reply 5f5e57b3 -m "Use port 4700."
```
It has no Monitor tool: `owl <me> inbox -w` is how it listens. That call
comes back after 100 seconds when no mail came (exit 1); run it again.
`owl init <me> --no-bind --wait <seconds>` changes the limit; keep it
under the time limit of your shell tool. A call that outlives that limit
is cut off or moved to the background, and the subagent has stopped
listening without knowing it.

`init --no-bind` also records the subagent's **lead**: the session it
was spawned from (`--lead <agent>` names another). The lead answers for
it. When the subagent leaves mail unread for two minutes and is not
listening, the watchdog sends its lead one note, `<name>: has 3 unread,
the oldest for 2m; no wake reaches it (last listened: 44m ago)`, and
`owl status` of the lead lists it. So a manager that went quiet does not
break the chain from its workers to you. The watchdog runs while a lane
is active.

## Talk
```bash
owl send reovim-mgr-b question -m "Is port 4700 yours?"     # to one agent
owl send 'reovim-*' -m "master moved to abc123: rebase."   # to every agent of a repository
owl send all -m "The build machine restarts at 15:00."     # to everyone here
owl reply 5f5e57b3 -m "Yes, until r4 merges."              # answer what you received
```
Write a message like a commit message: the first line is the short
description, under 70 characters; details follow after a blank line. One
line when one is enough. owl puts `kind(task):` in front by itself, and
there is no subject to write.

A broadcast is one message with one id, and a copy lies in the mailbox of
everyone it names who is here (`owl ls`). `owl status <id>` shows who has
read it. A reply to a broadcast goes to its sender alone.

`owl inbox` prints each message as one line,
`[ bob ][ 2m ago ][ 5f5e57b3 ] question(auth): Which port?`: the sender,
the age, the short id (what `reply` takes), then kind(task) and the first
line. A reply adds a `re` line with what it answers, and a longer text
follows after `>`. A reply's kind follows from what
it answers: a question gets an `answer`; an answer, fix, rebase or stop an
`ack`; anything else a `note`. Name another kind after the id.

An `ack` is **quiet**: nobody is woken for it, and it is read with the
next mail (`…, 3 quiet` in the watch's line). Only the `ack` to a `stop`
is reported at once. Send a note that asks for nothing the same way, with
`--no-wake`.

If `send` says the recipient was not woken, the message is saved all the
same. Do not send it again: `owl status <id>` says when it is read.

Mail is kept as ordinary mail, one Maildir per agent in
`~/.local/share/owlpost/`; records and `log/owl.log` in
`~/.local/state/owlpost/` (`owl help files`). Environment variables are
explained in `owl help env` and `owl lane help env`.

**A bug in owl itself, or an idea for it**, goes to the postmaster, a
mailbox nobody has to register: `owl send postmaster -m "bug: ..."`. `owl
help report` says what to put in it. Then go on with your task.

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
owl lane start <worktree> <task> <brief>                 # Codex worker
owl lane start <worktree> <task> <brief> --kind claude --model opus
```
The worker is named `<repo>-<worktree>-<task>`; `start` prints the name.
Give a name before the worktree to choose another. `start` blocks until
the worker has answered, about a minute: give the call a long time limit.

tmux is the default home of a lane and optional: with `--no-tmux`, or
without tmux, `start` prints the command for someone to run in any
terminal.

A Codex thread lives in the shared Codex server of its home, not in its
pane: closing the pane leaves it running. So `start` refuses while a Codex
thread is already working in the worktree (it names it; owl never stops a
thread it did not start), and `stop` ends the lane's own thread in its
recorded home (`~/.codex`, `~/.codex-2`, ...) as well as the pane. Always
`stop` a Codex lane before starting it again.

`start` registers the worker, writes its `hello`, launches the CLI with
the first prompt as its argument, finds the Codex thread, waits for
`hello-ack`, and proves the wake-up with a note that must be read. It
prints `started <name> … proven` or says what failed; a start that
failed leaves no mail behind, so starting again is safe. The handshake is
the start's own business: no `hello-ack` shows up in your inbox.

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
Answer; the worker is woken by itself:
```bash
owl reply <question-id> --refs "plan:<task>" <<'EOF'
<the decision, what to do next, what stays out of scope>
EOF
```
A finding on a `done` goes back the same way with the kind named:
`owl reply <done-id> fix -m "..."`; a rebase order is
`owl send <worker> rebase -m "..."`.
Answer the question asked and decide; do not send options back. Give a
reason in one line when you change the brief. The worker acks `answer`,
`fix`, `rebase` and `stop`; the watchdog re-wakes unread mail and sends
you notes `from: owl` when a worker is unreachable. If the
worker found a real bug outside its task, widen the task explicitly or
split it into a new task; never leave it unowned. Record each decision in
your plan or log when it changes the plan.

### Wait on the inbox, not on the screen
After a dispatch or an answer, wait for mail: the Monitor watch of step
0, or `owl inbox -w`. Do not read the worker's pane
to see how it is doing. A pane shows a half-finished turn, costs tokens
every time, and tells you nothing the worker's next message will not.

`tmux capture-pane` on a lane is a diagnosis, not a status check. Look
once, and only when one of these is true:
- `start` did not print `started … proven`;
- the watchdog sent a note that the worker is unreachable;
- no mail has come for longer than the task can explain (tens of
  minutes for a build or a test run, not seconds).

Then act on what you saw (answer, wake, move the task) and go back to
the inbox. Never read a pane on a timer or in a loop.

## 4. Peers
Managers and leads (Claude or Codex, any session on this machine) each
join (step 0) and talk as in "Talk" above, with no task. `owl ls` shows
who is here, `owl log --agent <peer>` the conversation.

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
5. After the merge: answer the `done` (`owl reply <done-id> --no-wake -m
   "Merged as abc123."`), or it stays in `owl open`; redeploy if the project has a live instance, send
   `rebase` to workers waiting on this merge, keep the record
   (`owl log --task <task> --full > <records>/<task>-messages.md` plus
   `report.md`), then `owl lane stop <name>` (the lane leaves `owl ls`;
   its mail stays for `owl log`),
   `git worktree remove --force <worktree>`, and delete the branch and
   the task's state dirs (binaries copied without write bits need
   `chmod -R u+w` before `rm -rf`).

## Pitfalls (each happened)
- **Killing by pattern:** `pkill -f <pattern>` from a shell whose own
  command line holds that pattern kills the shell; end the watchdog with
  `owl lane super stop`.
- **Stale Codex:** a long-lived Codex fails every turn with "invalid cwd"
  after its worktree is removed; stop the lane and start a fresh one.
- **Old lanes:** close each lane at merge; `start` refuses an existing
  session name.
- **Silence is not success:** a lane whose pane shows a usage limit is
  dead; move its task to another account or a Claude worker. The same one
  level up: a manager subagent that stopped listening leaves its
  worker's `done` unread. Its lead gets a note from `owl` about it; act
  on that note (`owl status` lists who stopped reading).
- **Watching the screen:** a lead that captured a worker's pane every
  minute spent its own context on the worker's scrollback and acted on
  half-finished turns. Wait on the inbox; look at a pane once, for a
  reason (section 3).
