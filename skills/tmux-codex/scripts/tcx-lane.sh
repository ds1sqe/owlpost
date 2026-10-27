#!/usr/bin/env bash
# Start or stop one worker lane: an agent in a tcx-owned tmux session.
# Usage:
#   tcx-lane.sh start <name> <worktree> <task> <brief> --lead <agent> [--kind codex|claude]
#   tcx-lane.sh stop  <name>
# start refuses when a Codex thread is already working in the worktree;
# stop also ends the lane's own thread in the shared Codex server.
# start registers the agent, writes its hello, launches the CLI with the
# first prompt as its argument (no typing), finds the Codex thread, waits
# for hello-ack and proves the wake transport with a note that must get a
# receipt. It also launches the supervisor (tcx-super.sh) for TCX_ROOT.
# The session is named after the agent.
# Env: TCX_CODEX (default: codex --yolo), TCX_CLAUDE (default: claude
#      --dangerously-skip-permissions), TCX_CODEX_HOME (default $CODEX_HOME,
#      else ~/.codex),
#      TCX_DIR task dir in the worktree (default tmp/tcx), TCX_ROOT,
#      TCX_WAKE Codex wake transport (default tmux; codex-queue opt-in).
#      Commands run under bash: programs only (no shell functions or
#      aliases, e.g. a fish codex2), and no quotes.
set -euo pipefail
S=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
worker_skill=$(cd "$S/../../tmux-codex-worker" && pwd)/SKILL.md
root=${TCX_ROOT:-$HOME/.local/state/tcx}
dir=${TCX_DIR:-tmp/tcx}
usage() { sed -n '2,19p' "$0" >&2; exit 2; }
die() { echo "$*" >&2; exit 1; }
agent() { TCX_ROOT=$root bash "$S/tcx-agent.sh" "$@"; }
pane() { tmux capture-pane -p -t "=$1:" 2>/dev/null | grep -v '^[[:space:]]*$' || true; }
# Wait up to $1 seconds for command $2.. to succeed.
wait_for() { local n=$1; shift; for _ in $(seq "$n"); do "$@" && return 0; sleep 1; done; return 1; }

start() {
  local name=$1 wt=$2 task=$3 brief=$4; shift 4
  local lead= kind=codex
  while [ $# -gt 0 ]; do
    case $1 in --lead) lead=${2:-} ;; --kind) kind=${2:-} ;; *) usage ;; esac
    shift 2 || usage
  done
  [ -n "$lead" ] || usage
  case $kind in codex|claude) ;; *) usage ;; esac
  [[ $name =~ ^[a-z0-9][a-z0-9-]*$ ]] || die "bad agent name: $name"
  [ -d "$wt" ] || die "no such worktree: $wt"
  wt=$(cd "$wt" && pwd -P)
  [ -f "$root/agents/$lead/agent" ] || die "unknown lead agent: $lead (tcx-agent.sh add $lead kind=claude wake=monitor owner=human)"
  tmux has-session -t "=$name" 2>/dev/null && die "session $name exists: tcx-lane.sh stop $name first"
  [ -e "$wt/$brief" ] || [ -e "$brief" ] || echo "warning: brief $brief not found; the worker resolves it from its cwd" >&2
  [ -z "$(git -C "$wt" status --porcelain 2>/dev/null)" ] || echo "warning: $wt is not clean" >&2
  mkdir -p "$wt/$dir"

  local home=${TCX_CODEX_HOME:-${CODEX_HOME:-$HOME/.codex}} cmd wake
  # A Codex worker is woken by typing into its own tcx-owned pane: codex
  # queue reaches the thread through the shared server, which keeps an old
  # lane's thread alive and would run the wake there too.
  if [ "$kind" = codex ]; then cmd=${TCX_CODEX:-codex --yolo}; wake=${TCX_WAKE:-tmux}
  else cmd=${TCX_CLAUDE:-claude --dangerously-skip-permissions}; wake=monitor; fi
  if [ "$kind" = codex ]; then
    # The shared Codex server keeps a stopped lane's thread loaded and can
    # run input on it, so a thread already working in this worktree would
    # race the new worker. Check the new home and the one this agent used
    # last; never stop a thread this start did not create.
    local h busy= idle= o
    local last; last=$(agent get "$name" codex_home 2>/dev/null) || last=
    [ "$last" = "$home" ] && last=
    for h in "$home" "$last"; do
      [ -n "$h" ] || continue
      o=$(python3 "$S/tcx-codex.py" "$h" others "$wt" -) || continue
      while read -r t st q; do
        [ -n "$t" ] || continue
        if [ "$st" = inProgress ] || [ "$q" -gt 0 ]; then busy+=" $t($st,$q queued,$h)"; else idle+=" $t"; fi
      done <<<"$o"
    done
    [ -z "$busy" ] || die "a Codex thread is already working in $wt:$busy. Stop its lane (tcx-lane.sh stop <lane>) or let it finish; tcx does not stop threads it did not start"
    [ -z "$idle" ] || echo "warning: idle Codex thread(s) loaded in $wt, left alone:$idle" >&2
  fi

  # The inbox survives a restart, so a new incarnation reads what it missed.
  agent add "$name" kind="$kind" wake="$wake" state=starting owner=tcx pane="$name" \
    cwd="$wt" task="$task" lead="$lead" codex_home="$home" thread= epoch= proven=
  local hello
  hello=$(TCX_ROOT=$root bash "$S/tcx-msg.sh" "$lead" "$name" hello --task "$task" <<EOF
name: $name
lead: $lead
task: $task
brief: $brief
dir: $dir
protocol: 3
EOF
)
  printf '%s\n' "TCX: You are agent $name in a tmux-codex lane. Read and follow the worker skill at $worker_skill. AGENT=$name LEAD=$lead TASK=$task BRIEF=$brief DIR=$dir TCX_ROOT=$root TCX_BIN=$S HELLO=$hello. Start by reading your inbox." > "$wt/$dir/first-prompt"

  # One supervisor per root; its lock turns repeat launches into no-ops.
  TCX_ROOT=$root setsid -f bash "$S/tcx-super.sh" >/dev/null 2>&1 </dev/null
  local t0; t0=$(date +%s)
  # tmux sessions get the server's environment, not ours: hand the CLI the
  # config the record names, or it reads (and trusts) a different one.
  local env=(-e "CODEX_HOME=$home")
  [ "$kind" = claude ] && env=(${CLAUDE_CONFIG_DIR:+-e "CLAUDE_CONFIG_DIR=$CLAUDE_CONFIG_DIR"})
  tmux new-session -d "${env[@]}" -s "$name" -c "$wt" -x 220 -y 50 "bash -c 'exec $cmd \"\$(cat $dir/first-prompt)\"'"
  tmux set -t "=$name:" remain-on-exit on >/dev/null

  # Prompts a tcx-owned pane may answer (Codex background server), or must
  # not; checked until the hello-ack, since a dialog can show up late.
  prompts() {
    local p; p=$(pane "$name")
    grep -qi 'trust this folder\|trust the files' <<<"$p" && { stop "$name" >/dev/null; die "the CLI asks to trust $wt: trust the repo once by hand, then start again"; }
    grep -qi 'database is locked' <<<"$p" && { stop "$name" >/dev/null; die "Codex state is locked: start lanes a few seconds apart"; }
    if grep -q 'background server' <<<"$p" && ! grep -q 'Ask Codex' <<<"$p"; then tmux send-keys -t "=$name:" 1; sleep 2; fi
  }
  local ack th=
  find_ack() { ack=$(grep -l "^re: $hello" "$root/agents/$lead"/inbox/*.md 2>/dev/null | xargs -r grep -l '^kind: hello-ack' | head -1); [ -n "$ack" ]; }
  for _ in $(seq 150); do
    prompts
    if [ "$kind" = codex ] && [ -z "$th" ]; then
      th=$(CODEX_HOME=$home agent thread "$wt" "$t0") && agent set "$name" thread="$th"
    fi
    find_ack && { [ "$kind" = claude ] || [ -n "$th" ]; } && break
    sleep 2
  done
  [ -n "$ack" ] || die "no hello-ack from $name after 300 s; look with: tmux attach -t $name"
  [ "$kind" = claude ] || [ -n "$th" ] || die "no Codex thread found for $wt; look with: tmux attach -t $name"
  local epoch; epoch=$(sed -n 's/^epoch: *//p' "$ack" | head -1)
  [[ $epoch =~ ^[0-9a-f]{8}$ ]] || die "hello-ack from $name has no valid epoch: $ack"
  agent set "$name" epoch="$epoch" state=ok

  # Prove the transport: a note woken only through it must get a receipt.
  local note
  note=$(TCX_ROOT=$root bash "$S/tcx-msg.sh" "$lead" "$name" note --task "$task" <<<"Transport check: read your inbox; no reply needed.")
  for _ in $(seq 18); do
    TCX_ROOT=$root TCX_WAKE_GAP=60 bash "$S/tcx-wake.sh" "$name" >/dev/null || true
    if wait_for 10 test -e "$root/agents/$name/receipts/$note"; then
      agent set "$name" proven="$wake $(date -u +%FT%TZ)"
      echo "started $name ($kind, task $task, epoch $epoch, wake $wake proven)"; return 0
    fi
  done
  die "$name started but $wake did not deliver within 180 s; look with: tmux attach -t $name"
}

stop() {
  local name=$1 kind= thread= home= out
  if [ -f "$root/agents/$name/agent" ]; then
    agent set "$name" state=stopped
    kind=$(agent get "$name" kind) thread=$(agent get "$name" thread) home=$(agent get "$name" codex_home)
  fi
  if tmux has-session -t "=$name" 2>/dev/null; then
    local quit=/quit
    [ "$kind" = claude ] && quit=/exit
    tmux send-keys -t "=$name:" C-u; sleep 1
    tmux send-keys -t "=$name:" -l "$quit"; sleep 1; tmux send-keys -t "=$name:" Enter; sleep 2
    tmux kill-session -t "=$name" 2>/dev/null || true
  fi
  # Closing the pane does not end the thread: the shared Codex server keeps
  # it and would run queued input on it. End the lane's own thread too.
  if [ "$kind" = codex ] && [ -n "$thread" ] && [ -n "$home" ]; then
    local rc=0
    out=$(python3 "$S/tcx-codex.py" "$home" stop "$thread" 2>&1) || rc=$?
    case $rc in
      0) sed 's/^/  /' <<<"$out" ;;
      4) ;;   # no shared server for that home (--no-daemon): nothing kept the thread
      *) echo "warning: could not end thread $thread in $home: $out" >&2 ;;
    esac
  fi
  echo "stopped $name"
}

case ${1:-} in
  start) shift; [ $# -ge 6 ] || usage; start "$@" ;;
  stop) shift; [ $# -eq 1 ] || usage; stop "$1" ;;
  *) usage ;;
esac
