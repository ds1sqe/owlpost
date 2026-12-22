# owlpost protocol (v4)

Agents (Claude Code or Codex CLI sessions, or anything that can run a
command) exchange mail as files. Each agent has a mailbox and watches it
itself; talking is writing into another agent's mailbox, one agent's or
many at once. **The letter is the file; a wake-up is only the owl tapping
at the window.** A lost, repeated or garbled wake-up costs a delay, never
a message. Any pairing works: Claude or Codex on either side, lead and
worker within a task, or peers.

Everything is done with one command, `owl`. The mail is `owl` itself;
lanes, wake-ups for agents that do not listen, and the watchdog are an
add-on to it, `owl lane ...`, which the mail knows nothing about.

## Agents
An agent has a name matching `[a-z0-9][a-z0-9-]*` and the address
`<name>@owl`. Its mail and its state are kept apart, in the conventional
places:

```text
~/.local/share/owlpost/<name>/      # mail: a Maildir   ($XDG_DATA_HOME)
  tmp/                               # a message while it is being written
  new/<utc stamp>-<id>               # unread
  cur/<utc stamp>-<id>:2,S           # read; reading moves the file here

~/.local/state/owlpost/             # state and logs    ($XDG_STATE_HOME)
  agents/<name>/agent                # registry record, `key: value` lines
  agents/<name>/wake                 # last wake attempt: time and transport
  agents/<name>/watch                # heartbeat of the agent's own watch or wait
  log/owl.log                        # wake-ups, lanes and the watchdog's events
  super.pid, super.lock              # the watchdog
```

A root (`--root <dir>`, else `$OWL_ROOT`, else `root:` in the config
below) puts both under one folder instead: `<dir>/mail` and
`<dir>/state`. Agents talk only when they share those folders.

`owl` finds the caller's name from `--as`, else `$OWL_AGENT`, else the
agent that ran `owl init` in the caller's tmux pane, else the nearest
`.owl/config` above the current directory. `owl init` writes that file;
`owl lane start` writes it in a worker's worktree. `owl <name> <command>`
is short for `--as <name>`, for an agent that exists: one that shares its
directory and pane with others (a subagent) names itself that way on
every call. A name is therefore never an `owl` command word, `owl` or
`all`.

Names say where an agent works: a session is `<repo>-<worktree>`, a lane
worker `<repo>-<worktree>-<task>`; `owl init` and `owl lane start` build
them when no name is given.

A lane's `.owl/` is also its task dir, called `DIR` below; owl adds it to
the repository's `.git/info/exclude`. Task artifacts stay there:
`DIR/status` (one line: `WORKING <phase>` | `QUESTION <id>` |
`BLOCKED <id>` | `DONE <hash>`) and `DIR/report.md` (commits, what
changed and why, verification with exact commands and counts, deviations
with the message ids that allowed them, anything pending).

## Messages
One file per message, never changed once written. A message is ordinary
mail, so any mail tool can open a mailbox:

```text
From: <agent>@owl
To: <agent>@owl                         or a broadcast address: all@owl, reovim-*@owl
Date: Tue, 15 Dec 2026 08:24:42 +0000
Message-ID: <<id>@owl>                  the id is a UUID (v4)
In-Reply-To: <<id>@owl>                 the message this answers ("re")
References: <<id>@owl>
Subject: <kind>(<task>): <first line of the body>
X-Owl-Protocol: 4
X-Owl-Kind: <kind>
X-Owl-Task: <task>                      absent for talk outside a task
X-Owl-Refs: plan:<name>, file:<path>:<line>, msg:<id>, commit:<hash>
X-Owl-Quiet: yes                        only on quiet mail; see Delivery
MIME-Version: 1.0
Content-Type: text/plain; charset=utf-8
Content-Transfer-Encoding: 8bit

<body: plain text, as short as the point allows>
```

A message is written like a commit message. The kind is its tag and the
task its scope; the sender writes only the text: a first line that is the
short description, under 70 characters, then a blank line and the details.
When one line is enough, the message is that line.

```
question(auth): Which port does the API use?

The config has 4700 and the README 8080.
```

Nobody types a subject. owl writes `Subject` from the first line, for mail
tools, and `owl inbox` shows each message in that shape after the sender,
the age and the short id.

Only an agent (one with a mailbox) can write, so that it can be answered.
Write them with `owl send <to>`, or `owl reply <id>` to answer one: the
answer goes to its sender, carries its task, and its kind follows from
what is answered (a question gets an `answer`; an answer, fix, rebase or
stop an `ack`; a hello a `hello-ack`; anything else a `note`). Delivery
is the Maildir way (written and synced in `tmp/`, renamed into `new/`),
then the recipient is woken. Once the message is delivered the command
succeeds, whether or not the wake got through.

Wherever an id is given (`--re`, `reply`, `status`), its first characters
are enough when they name one message; listings show eight.

**Broadcast.** `<to>` may name many agents: `all`, or a pattern in which
`*` stands for any run of characters (`reovim-*`). The message is written
once per recipient, with the same id and the address as typed in `To`,
into the mailbox of every agent it names who is here, the sender left
out. Here means: not stopped or failed, and not an agent without a
`notify` line that has not listened for an hour (`owl ls` lists exactly
these, and the report box, `postmaster`, which gets no broadcast). A
reply to a broadcast goes to its sender alone. A broadcast needs no `ack`
unless it gives an order.

| kind | sent by | meaning |
|---|---|---|
| hello | starter | opens a session; see Handshake |
| hello-ack | started agent | answers `hello` (`re` required) |
| question | anyone | a decision the sender needs; it keeps working on anything independent |
| answer | anyone | the decision asked for (`re` required) |
| note | anyone | information, no reply needed |
| fix | task lead | review finding: apply it as the brief says (amend the commit, or a new commit on top; amend when it says nothing), send `done` again |
| rebase | task lead | rebase onto the current base tip, rerun what moved, send `done` again |
| stop | task lead | stop servers and browsers, send `blocked` with body `stopped` |
| ack | task worker | read an answer/fix/rebase/stop; body = what it will do (`re` required) |
| done | task worker | finished; names the commit and points at the report |
| blocked | task worker | cannot continue; says why |

Roles belong to a task, not to an agent: a manager is lead to its
workers and a peer to another manager.

## Delivery
Delivery is at least once.
- Read with `owl inbox`: it prints every message in `new/`, oldest
  first, and moves each to `cur/` after printing it. That move is the
  receipt.
- `owl status <id>` tells a sender whether its message was read, and
  when, without reading anything; for a broadcast, one line per mailbox.
- Read the whole unread set on every wake-up, at start and at each phase
  change. A wake-up never needs to be acked.
- Order is the file name's timestamp; causality is `In-Reply-To` and
  `X-Owl-Refs`.
- **Quiet mail** wakes nobody, whether its reader listens or not. It lies
  in `new/`, counts as unread and is read with the next mail that is not
  quiet; the wake-up for that counts it (`1 new (w1 question 5f5e57b3), 3
  quiet`). The watchdog neither wakes for it nor reports it. An `ack` and
  a `hello-ack` are quiet, except the `ack` to a `stop`, which the lead
  waits for; `--no-wake` makes any other message quiet.
- Read is not dealt with. A message is **open** until whom it was sent to
  has replied to it (`In-Reply-To`), whatever the kind of the reply. A
  `question`, `done` and `blocked` wait for one, and an `answer`, `fix`,
  `rebase` and `stop`, whose reply is usually the `ack`.
  Other kinds and broadcasts are never open. A newer `done` of the same
  task closes the older one, and the end of a lane what it had open (the
  record's `since` holds the time). `owl open` lists them; a lead
  answers a `done` once it is merged.
- Acting twice on `fix`, `rebase` or `stop` must be harmless.

## Wake-ups
An agent listens to its own mailbox: `owl watch` (under Claude's Monitor
tool), or `owl wait` and `owl inbox -w`, which block until mail comes.
While one of them runs it rewrites the agent's `watch` heartbeat every
second, and a wait that returns closes it (the file then says `off`). An
agent whose heartbeat is under 10 s old and not closed is **listening**:
it sees new mail itself and nothing else is done.

For an agent that is not listening the mail does one thing: it looks for
a `notify` line in the agent's record, which names the add-on that wakes
the agent, and hands that add-on `wake <name>`. The lanes write `notify:
lane`. Nothing else a record says is run. Without the line the mail waits
in the mailbox and the sender is told so. `owl init` clears the line: a
wake-up belongs to the session it was set up for.

The text of a message is cleaned when it is saved: line ends become `\n`,
blank lines before the first line go, and every other control character
is replaced, so that no text can redraw a terminal or pass for a header.

A Codex lane worker listens through a Stop hook. Codex runs it each time
the model tries to end its turn; it runs `owl inbox -w` and, when mail
comes, exits 2 with it on stderr, which Codex hands to the model as the
next prompt in the same turn. `lane start` writes the hook into the
repository's `.codex/hooks.json`, in the main checkout and in the
worktree (Codex finds it through the worktree and reads and trusts the
main checkout's copy), kept out of git; the record's `hook` names the
key Codex knows it by. Codex runs it only when the project is trusted
and the hook's hash is recorded in the Codex home's `config.toml`, which
`lane start` does through the Codex app server (`hooks/list`,
`config/batchWrite`). The hook acts only for the worker whose recorded
Codex thread is the session Codex runs it for (Codex passes the session,
not its environment); any other Codex session of the repository, a
human's in the same worktree included, goes on at once. A hooks file owl
cannot read as plain JSON, or one git tracks, is left alone, and the lane
starts without a hook. The worktree's copy goes with its lane; the
repository's entry, and its trust in a Codex home, go with the last live
lane that uses them. With a
hook, the start's proof note is sent once the worker is listening and
goes through the hook (`wake hook proven, fallback tmux`).

`owl lane wake` is the fallback of the lanes, by the `wake` key of the
record. A wake-up says only "you have unread mail". One coalesced wake
per recipient: while a wake is pending and younger than the backoff, a new
message does not wake again. Event text names sender, kind and id for the
human; the file wins if they differ. Every attempt is a line in
`log/owl.log`.

| recipient that is not listening | fallback (`wake`) | when it cannot get through |
|---|---|---|
| Codex worker that listens through its Stop hook | none: it is listening; the hook prints the mail and Codex continues the turn with it | the fallback of its pane, once the hook has returned |
| Codex worker in an owl-owned pane | `tmux`: the marker below, typed into its pane only when its input box is empty (Tab while busy) | note to its lead |
| Codex in a pane a human types in, or with no pane | `codex-queue`: `CODEX_HOME=<home> codex queue --thread <uuid> --message <wake>` | alert on its own terminal; never typed |
| Claude worker (`monitor`), or an agent with no `notify` line | none; the mail waits until it listens again | note to its lead, or an alert if it has none; never typed |

A pane is `owner: owl` (started by `owl lane start` in tmux, no human
typing) or `owner: human`; owl never types into a human pane. A Codex
worker with an owl pane is not woken with `codex queue`: the shared Codex
server keeps a stopped lane's thread loaded and would run the wake there,
a second worker on the same mailbox.

tmux is optional. Mail needs none. A lane started with `--no-tmux` has no
owl pane, so its Codex worker is woken with `codex queue`. A record with
a pane also names its tmux server (`tmux: <socket>,<pid>`), and every
tmux call for that agent goes to that server.

A typed wake is wrapped in a marker:

```text
\OWL{1:<from>:<epoch8>:<uuid>}LWO/
regex: \\OWL\{1:[a-z0-9-]+:[0-9a-f]{8}:[0-9a-f-]{36}\}LWO/
```

A span counts only if `<uuid>` is an unread message in the reader's
mailbox and `<epoch8>` is the reader's current epoch. No marker is typed
for an agent that has no epoch yet. The reader strips valid spans,
handles them as wake-ups, and treats the rest of the input as the human's
possibly truncated text: quote it back and ask for the rest before acting
on it.

## Handshake
At lane start:
- `hello` body: `name`, `lead`, `task`, `brief`, `dir`, `protocol: 4`.
- `hello-ack` body: `epoch` (8 hex, new per incarnation), `kind`
  (claude|codex), `transports` accepted.
- The starter wakes over the lane's transport; `proven` enters the agent
  record only after a wake over it got a note read.
- After any restart the lane is started again: a new `hello`, a new
  epoch; old markers stop counting.

## Watchdog
One supervisor per state folder (`owl lane super`, 10 s tick; lanes start it,
it exits after 5 min with no active lane) measures every agent from
outside, never through model tool calls. A lane's `state` is `starting`
until its hello-ack, then `ok`; `failed` when its start gave up, `stopped`
after `owl lane stop`. The supervisor skips `failed` and `stopped`, and
leaves the mail of a `starting` agent to its start:
- alive: Codex: its owl pane exists and Codex still runs in it (a Codex
  agent with no pane counts as alive); others: the `watch` heartbeat is
  under 30 s old, or their owl pane is not dead and has printed something
  within the last minute. A Claude worker's watch ends with its Monitor and
  starts again only when the worker's command returns, so its pane shows
  that it works. A quiet long turn of Codex with a live process is alive;
- states `ok` → `suspect` (no liveness for 30 s) → `unreachable` (120 s;
  600 s for a Claude worker with no owl pane to ask). `suspect` is only
  logged. A lane's lead is told once of `unreachable`, and of the recovery
  from it. An agent that is no lane listens
  by waiting and is busy between two waits: with a lead its changes are
  only logged, without one `unreachable` is an alert;
- unread message older than 60 s: re-wake with backoff 60/120/240 s,
  cap 600 s, with jitter; two unanswered wakes, or one failed, move to
  the fallback: the typed marker for an owl pane, else a report, once
  for each message that is stuck. The report is a note to the agent's
  lead, or an alert when it has none (or its lead is gone): `<agent>:
  has N unread, the oldest for <age>; no wake reaches it (last listened:
  <age> ago)`, or `never`;
- an agent that is no lane and has a lead (a subagent) has nothing to be
  woken by: the same report goes to its lead once its oldest unread
  message has waited 120 s while it was not listening;
- `lead` is a record key of any agent. A lane gets it from `owl lane
  start`, a subagent from `owl init --no-bind` (the session it shares a
  pane or directory with, or `--lead <agent>`);
- a second top-level Codex thread working in a Codex lane's worktree, in
  the lane's home (an old lane's thread the shared server kept), is
  reported to the lane's lead once; the supervisor never stops it;
- findings go to the affected manager's mailbox from `owl@owl`, as a
  `note`.

A Codex thread runs in the shared Codex server of its home, not in its
pane. `owl lane stop` ends the lane's recorded thread there as well as
the pane, and `owl lane start` refuses while another Codex thread is
working in the worktree. A start that fails before the hello-ack takes
its `hello` back, so the next start's worker reads exactly one.

## Remotes
`owl remote add <name>` keeps a copy of another machine's store, laid out
as one, in `remotes/<name>/` of the state folder. The far end is `owl
serve` on its stdin and stdout. It says `owl serve 1 <version>`; the near
end says what it holds (`have <count>`, then a path `<agent>/<new or
cur>/<file>` a line), and `look` each time it wants what is new. The
answer is a line for each, with that many bytes after those that end in a
size:

```
now <seconds>                          the far clock
agent <name> <beat> <on|off> <size>    repo and state, lead, notify, health, task
move <path> <path>                     a message was read
gone <path>
mail <path> <mtime> <size>             a message file as it is
end
```
`owl serve` only reads.

## Reports
A bug in owl itself, or an idea for it, is a message to `postmaster`, a
mailbox nobody registers: it is there as soon as somebody writes to it,
and no agent can take its name. `owl help report` says what a report
holds. The maintainer reads it with `owl postmaster inbox`.

## Record
When a task ends, the lead keeps the task's messages
(`owl log --task <task> --full`) and `report.md` in its own records
before removing the worktree.
