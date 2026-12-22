# Changelog

## 0.8.1 (unreleased)
- Online in `owl view` is who has listened within the hour or is reached
  by a wake-up: no longer `postmaster` or an agent the watchdog found
  unreachable, silent for days, nor anybody of a remote that has not
  answered for an hour (#10).
- The room of a task is online, or kept in the list past its day, only
  while a worker that was started for it is there. The title counts the
  rooms that are online, whichever is open: `Rooms online 1, 1 not (o)`
  (#8).
- The unread counts are of messages that somebody who is here has still
  to read, each once and without quiet mail. The agents at the top are
  those who are here (#9).
- What is online on a remote is judged like this with 0.8.1 on both
  machines. An older owl over there does not say which task an agent is
  for, nor that it is unreachable.

## 0.8.0 (2026-12-22)
- Remotes: `owl remote add box` once, and `owl view` shows the mail of
  the owl on `box` below your own, through ssh and for reading only.
  `owl view box` shows it alone, `owl view --local` leaves it out. A
  remote that does not answer is named with since when, and its mail as
  it was stays in sight. Both machines need this version. New words, so
  no longer names for agents: `remote` and `serve`.
- `o` in `owl view` says why nothing is listed: `srv: nobody online, last
  heard 7h ago`.

## 0.7.0 (2026-12-22)
- `o` in `owl view` shows only what is online: the rooms where two of
  the people have listened within the hour or are woken by the lanes,
  and of their people only these.

## 0.6.0 (2026-12-22)
- `owl view` lists the rooms where something goes on. One that had no
  mail for a day is counted, not listed, unless two of its people are
  here; `a` lists all. The people who are here come first.
- Scrolled up in a long message of `owl view`, a wider pane keeps you in
  it instead of going back to its first line, and with the gap between
  two talks at the top the view follows the lower one.
- `owl lane start --model <name>` chooses the worker's model. It is
  added to the lane's command, the usual one or that of `OWL_CLAUDE` and
  `OWL_CODEX`; the lane keeps it when it is started again, and `owl lane
  ls` shows it.
- The watchdog no longer takes a Claude worker in a long command for one
  that is gone: a lane whose pane goes on printing is alive. `suspect` is
  only logged; a lead is told of `unreachable`, once, and of the recovery
  from it. Without a pane to ask, a Claude worker has 10 minutes, not 2.
- Mail that asks for nothing is quiet: an `ack`, a `hello-ack` and
  whatever is sent with `--no-wake` wakes nobody, also not a reader who
  listens. It is read with the next mail, and the line for that counts
  it: `inbox lead: 1 new (worker question 5f5e57b3), 3 quiet`. The `ack`
  to a `stop` is reported at once, as before.
- `owl open [<name or pattern>]` lists what still waits for a reply,
  read or not: questions, `done` and `blocked` nobody answered, orders
  nobody acknowledged. Any reply closes one, a newer `done` closes the
  older one of its task, and `owl lane stop` what its lane had open.
  `owl status` says how many there are.

## 0.5.0 (2026-12-22)
- `owl log --agent` and `owl ls` take a name pattern, quoted, as
  `owl send` does. `owl ls 'reovim-*'` says whom a broadcast would
  reach before it is sent; `owl ls <name>` lists one agent, gone or not.
- `owl log` says on stderr when no message fits its filters: a misspelt
  name no longer reads like an agent without mail.
- `owl view` names the agents a broadcast reached, and marks who has
  read it and who has not.
- `owl view` shows answers as a tree below what they answer, folded into
  one row except in the talk that goes on. A click on the row unfolds
  them, `f` those of the whole room.
- Scrolled up in a room of `owl view`, the rows you read stay where they
  are when mail comes in.
- The panes of `owl view` change size: drag the border between two, or
  press `<` `>`, `-` `+`, `[` `]`; `0` puts them back.

## 0.4.0 (2026-12-22)
- `owl view`: the mail as chat rooms in a terminal, for you to read
  along. A room for each repository and topic, the people in it and
  whether they listen, read receipts, and the newest mail of all rooms,
  kept up to date, by keys or by mouse. It only reads. Behind the new
  cargo feature `view` (on by default; it brings ratatui).
  `cargo install owlpost --no-default-features` is still the mail alone,
  with no dependency.
- The mail and state folders are made for their owner alone (mode 0700).
  A store an older owl made keeps its mode:
  `chmod 700 ~/.local/share/owlpost ~/.local/state/owlpost`.
- `owl inbox --full` and `owl log --full` print a line of a message
  after a `>` when its ASCII signs start with `==>`: blanks and signs
  that are not drawn do not hide it. A line that reads `==> ...` with
  no `>` before it is owl's own.
- The lanes run on macOS: the watchdog is started without `setsid`
  where there is none, and looked up without `/proc`. `lane start` says
  so when it cannot start one.
- A Stop hook that Codex does not load (the repository is not trusted)
  is taken out of `.codex/hooks.json` again, not left behind.
- `Cargo.toml` names the Rust a build needs (1.89).
- `owl help report` says where a bug in owl itself goes.
- README: what a lane changes on the machine, a security section, the
  platforms, and a two-terminal start.
- `tests/run.sh` no longer fails for a dash in the temporary folder's
  path, and refuses to run below a folder that is bound to an agent.

## 0.3.3 (2026-12-16)
- A Codex lane worker listens through its own Stop hook: when it ends a
  turn the hook waits for mail and hands it over, and while it waits
  nothing is typed into its pane. The typed wake-up stays the fallback.
  `lane start` writes and trusts the hook; the last `lane stop` of a
  repository takes both back (#2).

## 0.3.2 (2026-12-16)
- A lead is told when an agent it leads leaves mail unread and nothing
  wakes it: `owl init --lead`, a note from the watchdog, and a line in
  `owl status` and `owl lane ls` (#1).

## 0.3.1 (2026-12-15)
The first version published (0.3.0 was not): `owl`, one binary in place
of the tmux-codex scripts.
- A mailbox per agent, direct messages, broadcasts (`all`, `'name-*'`),
  read receipts, and a help page per command.
- The lanes are an add-on behind the `lane` feature; without it owl has
  no dependency.
- `owl inbox` prints a message as one line; `--full` prints the file.
- A message's text is cleaned when it is saved: control characters are
  replaced, so it cannot redraw a terminal.
- `postmaster`: a report box for bugs in owl and ideas for it.
