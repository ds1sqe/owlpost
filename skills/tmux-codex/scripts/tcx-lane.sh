#!/usr/bin/env bash
# Start or stop one worker lane: an agent in a tcx-owned tmux session.
# Usage:
#   tcx-lane.sh start <name> <worktree> <task> <brief> --lead <agent> [--kind codex|claude]
#   tcx-lane.sh stop  <name>
# start registers the agent, writes its hello, launches the CLI with the
# first prompt as its argument (no typing), finds the Codex thread, waits
# for hello-ack and proves the wake transport with a note that must get a
# receipt. It also launches the supervisor (tcx-super.sh) for TCX_ROOT.
# The session is named after the agent.
# Env: TCX_CODEX (default: codex --yolo), TCX_CLAUDE (default: claude
#      --dangerously-skip-permissions), TCX_CODEX_HOME (default ~/.codex),
#      TCX_DIR task dir in the worktree (default tmp/tcx), TCX_ROOT.
#      Commands must not contain quotes.
set -euo pipefail
S=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
worker_skill=$(cd "$S/../../tmux-codex-worker" && pwd)/SKILL.md
root=${TCX_ROOT:-$HOME/.local/state/tcx}
dir=${TCX_DIR:-tmp/tcx}
usage() { sed -n '2,14p' "$0" >&2; exit 2; }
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

  local home=${TCX_CODEX_HOME:-$HOME/.codex} cmd wake
  if [ "$kind" = codex ]; then cmd=${TCX_CODEX:-codex --yolo}; wake=codex-queue
  else cmd=${TCX_CLAUDE:-claude --dangerously-skip-permissions}; wake=monitor; fi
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
  tmux new-session -d -s "$name" -c "$wt" -x 220 -y 50 "bash -c 'exec $cmd \"\$(cat $dir/first-prompt)\"'"
  tmux set -t "=$name:" remain-on-exit on >/dev/null

  # Prompts a tcx-owned pane may answer (Codex background server), or must not.
  local ok=
  for _ in $(seq 60); do
    local p; p=$(pane "$name")
    grep -qi 'trust this folder\|trust the files' <<<"$p" && { stop "$name" >/dev/null; die "the CLI asks to trust $wt: trust the repo once by hand, then start again"; }
    grep -qi 'database is locked' <<<"$p" && { stop "$name" >/dev/null; die "Codex state is locked: start lanes a few seconds apart"; }
    if grep -q 'background server' <<<"$p" && ! grep -q 'Ask Codex' <<<"$p"; then tmux send-keys -t "=$name:" 1; sleep 2; continue; fi
    [ "$kind" = claude ] && { ok=1; break; }
    local th; th=$(find_thread "$home" "$wt" "$t0") && { agent set "$name" thread="$th"; ok=1; break; }
    sleep 2
  done
  [ -n "$ok" ] || die "$kind did not start in $name; look with: tmux attach -t $name"

  local ack
  find_ack() { ack=$(grep -l "^re: $hello" "$root/agents/$lead"/inbox/*.md 2>/dev/null | xargs -r grep -l '^kind: hello-ack' | head -1); [ -n "$ack" ]; }
  wait_for 300 find_ack || die "no hello-ack from $name after 300 s; look with: tmux attach -t $name"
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

# Newest rollout created since $3 whose session_meta cwd is the worktree.
find_thread() {
  local home=$1 wt=$2 t0=$3 f
  f=$(find "$home/sessions" -name 'rollout-*.jsonl' -newermt "@$t0" 2>/dev/null |
      while read -r r; do head -1 "$r" | grep -qF "\"cwd\":\"$wt\"" && echo "$r"; done | sort | tail -1)
  [ -n "$f" ] || return 1
  grep -oE '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.jsonl$' <<<"$f" | sed 's/\.jsonl$//'
}

stop() {
  local name=$1
  [ -f "$root/agents/$name/agent" ] && agent set "$name" state=stopped
  tmux has-session -t "=$name" 2>/dev/null || { echo "no session $name"; return 0; }
  local quit=/quit
  [ "$(agent get "$name" kind 2>/dev/null)" = claude ] && quit=/exit
  tmux send-keys -t "=$name:" C-u; sleep 1
  tmux send-keys -t "=$name:" -l "$quit"; sleep 1; tmux send-keys -t "=$name:" Enter; sleep 2
  tmux kill-session -t "=$name" 2>/dev/null || true
  echo "stopped $name"
}

case ${1:-} in
  start) shift; [ $# -ge 6 ] || usage; start "$@" ;;
  stop) shift; [ $# -eq 1 ] || usage; stop "$1" ;;
  *) usage ;;
esac
