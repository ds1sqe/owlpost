# tmux-codex protocol (v3)

Agents (Claude Code or Codex CLI sessions) exchange messages as files.
**Files are the messages; a transport only wakes the recipient.** A lost,
repeated or garbled wake-up costs a delay, never a message. Any pairing
works: Claude or Codex on either side, lead/worker within a task or peers.

## Agents
An agent has a name matching `[a-z0-9][a-z0-9-]*`. State lives under
`TCX_ROOT` (default `~/.local/state/tcx`):

```text
$TCX_ROOT/agents/<name>/
  agent            # registry record from the handshake
  inbox/<utc yyyymmddThhmmss.nnnnnnnnn>-<id>.md
  receipts/<id>    # written by the recipient once it has read <id>
  wake             # last wake attempt: time, transport, result
  watch            # heartbeat touched by the agent's own watch
```

Task artifacts stay in the worker's worktree: `DIR/status` (one line:
`WORKING <phase>` | `QUESTION <id>` | `BLOCKED <id>` | `DONE <hash>`) and
`DIR/report.md` (commits, what changed and why, verification with exact
commands and counts, deviations with the message ids that allowed them,
anything pending).

## Messages
One file per message in the recipient's inbox, immutable, written to a
hidden `.tmp` name and renamed. Write them with `tcx-msg.sh`.

```markdown
---
v: 3
id: <uuid v4>
from: <agent>
to: <agent>
task: <task>      # absent for peer talk outside a task
kind: <kind>
re: <uuid>        # the message this replies to
refs: [plan:<name>, file:<path>:<line>, msg:<uuid>, commit:<hash>]
---
<body: plain text, as short as the point allows>
```

| kind | sent by | meaning |
|---|---|---|
| hello | starter | opens a session; see Handshake |
| hello-ack | started agent | answers `hello` (`re` required) |
| question | anyone | a decision the sender needs; it keeps working on anything independent |
| answer | anyone | the decision asked for (`re` required) |
| note | anyone | information, no reply needed |
| fix | task lead | review finding: amend the commit, send `done` again |
| rebase | task lead | rebase onto the current base tip, rerun what moved, send `done` again |
| stop | task lead | stop servers and browsers, send `blocked` with body `stopped` |
| ack | task worker | read an answer/fix/rebase/stop; body = what it will do (`re` required) |
| done | task worker | finished; names the commit and points at the report |
| blocked | task worker | cannot continue; says why |

Roles belong to a task, not to an agent: a manager is lead to its
workers and a peer to another manager.

## Delivery
Delivery is at least once.
- Read with `tcx-inbox.sh <self>`: it prints every message without a
  receipt, oldest first, and writes each receipt after printing it.
- Read the whole unread set on every wake-up, at start and at each phase
  change. A wake-up never needs to be acked.
- Order is the file name's timestamp; causality is `re` and `refs`.
- Acting twice on `fix`, `rebase` or `stop` must be harmless.

## Wake-ups
A wake-up says only "inbox dirty". One coalesced wake per recipient:
while a wake is pending and younger than the backoff, a new message does
not wake again. Event text names sender, kind and id for the human; the
file wins if they differ.

Transports, by recipient:

| recipient | wake | when it cannot get through |
|---|---|---|
| Codex worker (tcx-owned pane) | the marker below, typed into its pane only when its input box is empty (Tab while busy) | note to its lead |
| Codex lead (human pane) | `CODEX_HOME=<home> codex queue --thread <uuid> --message <wake>` | alert on its own terminal; never typed |
| Claude | Monitor running `tcx-watch.sh <self>` | note to its lead, or an alert if it has none; never typed |

A pane is `owner: tcx` (started by `tcx-lane.sh`, no human typing) or
`owner: human`; tcx never types into a human pane. Codex workers are not
woken with `codex queue`: the shared Codex server keeps a stopped lane's
thread loaded and would run the wake there, a second worker on the same
inbox.

A typed wake is wrapped in a marker:

```text
\TCX{1:<from>:<epoch8>:<uuid>}XCT/
regex: \\TCX\{1:[a-z0-9-]+:[0-9a-f]{8}:[0-9a-f-]{36}\}XCT/
```

A span counts only if `<uuid>` is an unread message in the reader's
inbox and `<epoch8>` is the reader's current epoch. The reader strips
valid spans, handles them as wake-ups, and treats the rest of the input
as the human's possibly truncated text: quote it back and ask for the
rest before acting on it.

## Handshake
At lane start or first contact:
- `hello` body: `name`, `kind` (claude|codex), `version`, `task`,
  `protocol: 3`, `transports` offered.
- `hello-ack` body: `epoch` (8 hex, new per incarnation), `kind`,
  `codex_home` or Claude session id, `thread` (Codex thread uuid),
  `pane` and `owner` if in tmux, `transports` accepted.
- The starter wakes over each accepted transport; a transport enters the
  `agent` record only after a wake over it produced a receipt.
- After any restart the agent sends a new `hello` with a new epoch; old
  markers stop counting.

## Watchdog
One supervisor per `TCX_ROOT` (`tcx-super.sh`, 10 s tick; lanes start
it, it exits after 5 min with no active lane) measures every agent from
outside, never through model tool calls:
- alive: Codex: its tcx pane exists and Codex still runs in it; Claude:
  its `watch` heartbeat is under 30 s old. A quiet long turn with a live
  process is alive;
- states `ok` → `suspect` (no liveness for 30 s) → `unreachable` (120 s);
- unread message older than 60 s: re-wake with backoff 60/120/240 s,
  cap 600 s, with jitter; two failed wakes on a transport move to the
  next one;
- a Claude watch heartbeat older than 30 s raises an alert;
- a second top-level Codex thread working in a Codex lane's worktree, in
  the lane's home (an old lane's thread the shared server kept), is
  reported to the lane's lead once; the supervisor never stops it;
- findings go to the affected manager's inbox as `from: tcx`, `kind: note`.

A Codex thread runs in the shared Codex server of its home, not in its
pane. `tcx-lane.sh stop` ends the lane's recorded thread there as well as
the pane, and `tcx-lane.sh start` refuses while another Codex thread is
working in the worktree.

## Record
When a task ends, the lead keeps the task's messages
(`tcx-log.sh --task <task> --full`) and `report.md` in its own records
before removing the worktree.
