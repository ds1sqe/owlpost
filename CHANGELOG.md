# Changelog

## 0.3.4 (unreleased)
- The mail and state folders are made for their owner alone (mode 0700).
  A store an older owl made keeps its mode:
  `chmod 700 ~/.local/share/owlpost ~/.local/state/owlpost`.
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
