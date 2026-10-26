# tmux-codex protocol (v2)

One lead (Claude) and one worker (Codex) per task. **Files are the
messages; tmux only wakes the other side.** A lost keystroke loses
nothing, because every message is a file the other side reads on its next
wake-up or poll.

`DIR` is the task's exchange directory inside the worker's worktree
(default `tmp/tcx`, git-ignored). `TASK` is the task's short name.

## Messages: `DIR/msg/`
One file per message, append-only: never edited or deleted during the
task. Name `<UTC yyyymmddThhmmss>-<id>.md`. Written to a
hidden `.tmp` name, then renamed, so a reader never sees half a file.
Write them with `tcx-msg.sh` (it prints the id).

```markdown
---
id: <uuid v4>
from: lead | codex
kind: question | answer | fix | rebase | stop | ack | done | blocked
re: <uuid>        # the message this replies to; required for answer, ack
refs: [plan:<name>, file:<path>:<line>, msg:<uuid>, commit:<hash>]
---
<body: plain text, as short as the point allows>
```

| kind | from | meaning |
|---|---|---|
| question | codex | a decision the worker needs; it keeps working on anything independent |
| blocked | codex | it cannot continue; says why (body `stopped` after a `stop`) |
| done | codex | finished; names the commit and points at the report |
| ack | codex | read a lead message; `re` = its id; body = what it will do |
| answer | lead | the decision asked for (`re` = the question) |
| fix | lead | review finding: amend the commit, send `done` again |
| rebase | lead | rebase onto the current base tip, rerun what moved, send `done` again |
| stop | lead | stop servers and browsers, send `blocked` with body `stopped` |

The worker acks every lead message. A lead message with no `ack` after
about 5 minutes gets its wake-up resent. `refs` records what a message
relies on; the final report cites message ids for every decision it used.

## Wake-ups (one line, no content beyond the id)
- lead → worker: `LEAD: msg <id>` typed into the worker's pane.
- worker → lead: `CODEX <TASK>: msg <id>` typed into the lead's pane.
  Skipped while the lead's watch is live (it touches `DIR/watch` every
  few seconds): the watch already delivers the message, and typing into
  the lead's pane splices into whatever the user is typing there.

A wake-up is never an instruction. The reader opens the file, and
re-reads any unread files, on every wake-up. The worker also checks `msg/`
at each phase change, and the lead also runs a file watch, so a lost
wake-up is only a delay.

## Status: `DIR/status`
One line, overwritten, for a quick view; the message files are
authoritative:
`WORKING <phase>` | `QUESTION <id>` | `BLOCKED <id>` | `DONE <hash>`.

## Report: `DIR/report.md`
Written before `done` or `blocked`: the commits, what changed and why,
verification with exact commands and counts, live evidence, deviations
from the brief with the message ids that allowed them, and anything
pending.

## Record
At merge the lead copies `DIR/msg/` and `DIR/report.md` into its own
records (for example a plan tree's `runs/<task>/`) before removing the
worktree.
