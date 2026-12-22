//! What `owl lane help` prints.

use crate::help::Command;

pub const LANE_ENV: &str = "\
Environment variables of the lanes (all optional; times are in seconds)

The workers
  OWL_CODEX          the command a Codex lane runs    (default: codex --yolo)
  OWL_CLAUDE         the command a Claude lane runs   (default: claude --dangerously-skip-permissions)
                     Both run under bash: a program and its arguments, no quotes,
                     no shell function or alias. For the model alone there is
                     `lane start --model`.
  OWL_CODEX_HOME     the Codex home (account) a lane runs with
                     (default $CODEX_HOME, else ~/.codex; same as lane start --codex-home)
  OWL_WAKE           how a Codex lane is woken when it is not listening: tmux
                     (typed into its own pane, the default) or codex-queue
  OWL_WAKE_GAP       an unanswered wake-up is not repeated within this time (120)
  OWL_HOOK_WAIT      how long a Codex worker's Stop hook waits for mail before
                     it lets the turn end (3300; Codex stops it at 3600)
  OWL_HOOK_PROOF     how long a start waits for the hook to listen before it
                     proves the fallback instead (120)
  OWL_CODEX_BIN      the codex program owl asks about hooks and config (codex)

The watchdog (`owl lane super`)
  OWL_SUPER_TICK     how often it checks every agent (10)
  OWL_SUSPECT        no sign of life for this long marks an agent `suspect` (30);
                     that is only logged
  OWL_UNREACHABLE    ... and for this long, `unreachable`, which its lead is told
                     (120; five times that for a Claude worker without a pane)
  OWL_REWAKE         unread mail this old gets another wake-up; the delay then
                     doubles: 120, 240, up to 600 (60)
  OWL_JITTER         up to this much random delay on each re-wake, so lanes are
                     not woken in step (10)
  OWL_SUPER_IDLE     it exits after this long with no active lane (300)
  OWL_NOTIFY         1: alerts also go to the desktop through notify-send (off)

CODEX_HOME and CLAUDE_CONFIG_DIR are passed on to a worker. The mail's own
variables are in `owl help env`.";

pub const LANE_OVERVIEW: &str = "\
owl lane: workers in lanes, an add-on to the owl mailboxes

A lane is one task in one git worktree with one worker (Codex or Claude). Its
lead starts it, talks to it by mail, and stops it after the merge.

  start ...          start a worker and prove it can be woken
  stop <name>        quit the worker and close its lane
  ls                 the lanes I lead, and the watchdog
  attach             make this Codex session wakeable while it is not listening

Repairs
  super [stop]       the watchdog (a start launches it; it ends by itself)
  wake <agent>       wake an agent about its unread mail
  codex ...          inspect or end threads in a shared Codex server
  thread <cwd>       the newest Codex thread started in a directory

Guides
  owl lane help lead        how to lead workers
  owl lane help worker      how to work one task for a lead
  owl lane help env         the variables of the workers and the watchdog
  owl lane help <command>   options and examples

Built without the lanes and the viewer, owl is only the mail:
  cargo install owlpost --no-default-features";

pub const LANE_COMMANDS: [Command; 8] = [
    Command {
        name: "start",
        usage: "owl lane start [<name>] <worktree> <task> <brief> [--kind codex|claude] [--trust] [--lead <agent>] [--codex-home <dir>] [--model <name>] [--no-tmux]",
        detail: "\
Registers the worker, writes its first letter, launches its CLI in a tmux
session named after it inside <worktree>, waits for the worker's reply and
proves that it can be woken. It prints `started <name> ... proven`, or says
what failed. A start that failed leaves no mail behind; starting again is safe.

A Codex worker gets a Stop hook first: when it ends a turn the hook waits for
its mail and hands it over, so nothing is typed into its pane (`wake hook
proven`). The hook goes into the repository's .codex/hooks.json, out of git,
and is trusted in the Codex home's config.toml; `lane stop` takes both back.
Codex loads it only in a trusted project: --trust records that trust too.

  <name>              the worker's name. Left out, it is <repo>-<worktree>-<task>
                      (`owl help names`).
  <task>              a short name for the work, [a-z0-9-]
  <brief>             the file that describes the task, readable from the worktree
  --kind codex|claude which CLI to run (default codex)
  --trust             trust the repository in the Codex home, or accept the CLI's
                      \"trust this folder?\" dialog in the lane's own pane (the
                      first start in a Codex home that has not seen the repository)
  --lead <agent>      the worker's lead (default: you)
  --codex-home <dir>  the Codex home to run with, to use another account
  --model <name>      the model the worker runs on, passed to its CLI as it is.
                      The lane keeps it: started again without --model it runs
                      on the same one, until another is named.
  --no-tmux           do not launch anything: print the command for you to run in
                      any terminal, and wait for the worker there. This is also
                      what happens when tmux is not installed.

The call blocks until the worker has answered, about a minute.

Examples:
  git worktree add -b feat/x wt/x main
  owl lane start wt/x x plans/x.md               # named <repo>-x-x
  owl lane start lane-y wt/y y plans/y.md --kind claude --model opus",
    },
    Command {
        name: "stop",
        usage: "owl lane stop <name>",
        detail: "\
Quits the worker, closes its tmux session and ends its Codex thread, which
would otherwise keep running in the shared Codex server. A Codex worker's Stop
hook goes too: from its worktree, and from the repository's .codex/hooks.json
with its trust in the Codex home unless another live lane still uses them. The
lane leaves `owl ls`; its mail stays for `owl log`.",
    },
    Command {
        name: "ls",
        usage: "owl lane ls",
        detail: "\
The lanes you lead, each with its state, health, task and unread mail; the
other agents you lead (subagents), each with its unread mail and whether it
listens; and whether the watchdog runs.",
    },
    Command {
        name: "attach",
        usage: "owl lane attach [--codex-home <dir>]",
        detail: "\
For a Codex session that is an agent (`owl init`) but not a lane: run it
inside the session. It finds the session's Codex thread and records how to
reach it, so that mail which arrives while the session is not listening wakes
it through `codex queue`. A turn that starts `OWL: inbox <me> has N unread`
is such a wake-up.

  --codex-home <dir>   the session's Codex home (default $CODEX_HOME, else ~/.codex)",
    },
    Command {
        name: "super",
        usage: "owl lane super [stop]",
        detail: "\
Runs until no lane has been active for a while. Every few seconds it checks
each agent from outside: is it alive, does it have mail it was not woken for.
It wakes again with growing pauses, and when no wake-up gets through it writes
a note to the agent's lead. It never types into a pane a human types in.

A Claude worker is alive while it listens or its pane prints. A lead hears
about a lane that is unreachable (`suspect` is only logged) or that no wake-up
reaches, and about a subagent it leads whose mail has waited longer than
OWL_UNREACHABLE while it was not listening: how many are unread, for how long,
and when it last listened. An agent with no lead gets an alert in the log instead.

One runs per state folder; a second one exits at once. Its events are printed
and written to log/owl.log. The timings are in `owl lane help env`.

  stop   end the running watchdog",
    },
    Command {
        name: "wake",
        usage: "owl lane wake <agent>",
        detail: "\
An agent that listens (its watch or wait is running) needs no wake-up. One
that does not is woken the way its record says: a marked line typed into its
own owl-owned tmux pane (only when its input box is empty), or `codex queue`.
One wake-up covers all its unread mail; a second one is held back while the
first is still unanswered. `owl send` runs this for a lane's worker by itself.

Exit 0: woken, already pending, or nothing unread. Exit 3: the mail is saved
but nothing woke the agent. Exit 1: the transport failed.",
    },
    Command {
        name: "codex",
        usage: "owl lane codex <codex-home> loaded\n       owl lane codex <codex-home> info <thread>\n       owl lane codex <codex-home> stop <thread>\n       owl lane codex <codex-home> others <cwd> <thread|->",
        detail: "\
A Codex thread lives in the shared server of its Codex home, not in its pane:
closing the pane leaves it running. These commands talk to that server.

  loaded   the ids of the threads it has loaded
  info     <cwd> <parent|-> <status of the last turn> <queued inputs>
  stop     clear the thread's queue, interrupt a running turn, archive it
  others   other top-level threads working in <cwd>, leaving out <thread>

Exit 4 when no server runs for that home.

Examples:
  owl lane codex ~/.codex loaded
  owl lane codex ~/.codex others \"$PWD\" -",
    },
    Command {
        name: "thread",
        usage: "owl lane thread <cwd> [<since>]",
        detail: "\
Prints the id of the newest Codex thread started in <cwd> (uses $CODEX_HOME),
written since <since> (seconds since 1970; default: the last day). Exit 1 when
there is none.",
    },
];

pub fn lane_command(name: &str) -> Option<&'static Command> {
    LANE_COMMANDS.iter().find(|c| c.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lane_command_is_listed_and_has_a_page() {
        for c in &LANE_COMMANDS {
            assert!(
                LANE_OVERVIEW.contains(&format!("  {}", c.name)),
                "{} is in no list",
                c.name
            );
            assert!(
                c.usage.starts_with(&format!("owl lane {}", c.name)),
                "{}",
                c.name
            );
            assert!(!c.detail.is_empty(), "{}", c.name);
        }
    }
}
