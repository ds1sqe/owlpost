#!/usr/bin/env bash
# Start or stop one Codex worker lane (one tmux session = one task).
# Usage:
#   tcx-lane.sh start <session> <worktree> <task> <brief> [lead-pane]
#   tcx-lane.sh stop  <session>
# Env: TCX_CODEX  command that starts Codex (default: codex --yolo)
#      TCX_DIR    exchange dir inside the worktree (default: tmp/tcx)
# lead-pane defaults to the pane this script runs in ($TMUX_PANE).
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
worker_skill=$(cd "$here/../../tmux-codex-worker" && pwd)/SKILL.md
codex_cmd=${TCX_CODEX:-codex --yolo}
dir=${TCX_DIR:-tmp/tcx}

pane() { tmux capture-pane -p -t "$1" 2>/dev/null | grep -v '^[[:space:]]*$' || true; }
busy() { pane "$1" | tail -8 | grep -q 'esc to interrupt'; }
ready() { local p; p=$(pane "$1" | tail -8); grep -q 'Ask Codex\|? for shortcuts' <<<"$p" && ! grep -q 'esc to interrupt' <<<"$p"; }

start() {
  local s=$1 wt=$2 task=$3 brief=$4 lead=${5:-}
  [ -d "$wt" ] || { echo "no such worktree: $wt" >&2; exit 2; }
  [ -e "$brief" ] || echo "warning: brief $brief not found from here; the worker resolves it from its cwd" >&2
  if tmux has-session -t "=$s" 2>/dev/null; then
    echo "session $s exists: close its Codex (tcx-lane.sh stop $s) first; typing into it would reach the old worker" >&2; exit 1
  fi
  if [ -z "$lead" ]; then
    [ -n "${TMUX_PANE:-}" ] || { echo "not inside tmux: pass the lead pane (session:window.pane)" >&2; exit 2; }
    lead=$(tmux display -p -t "$TMUX_PANE" '#{session_name}:#{window_index}.#{pane_index}')
  fi
  [ -z "$(git -C "$wt" status --porcelain 2>/dev/null)" ] || echo "warning: $wt is not clean" >&2
  rm -rf "${wt:?}/$dir" && mkdir -p "$wt/$dir/msg"

  tmux new-session -d -s "$s" -c "$wt" -x 220 -y 50
  for _ in $(seq 20); do [ -n "$(pane "$s")" ] && break; sleep 0.5; done
  sleep 1
  # Keys typed before the shell is ready run together into one command line.
  tmux send-keys -t "$s" -l "$codex_cmd"; sleep 1; tmux send-keys -t "$s" Enter

  local ok=
  for _ in $(seq 120); do
    local p; p=$(pane "$s")
    if grep -q 'background server' <<<"$p" && ! grep -q 'Ask Codex' <<<"$p"; then tmux send-keys -t "$s" 1; sleep 2; continue; fi
    grep -qi 'database is locked' <<<"$p" && { echo "Codex state is locked: start lanes a few seconds apart" >&2; exit 1; }
    ready "$s" && { ok=1; break; }
    sleep 1
  done
  [ -n "$ok" ] || { echo "Codex did not become ready in $s; look with: tmux attach -t $s" >&2; exit 1; }
  # The input box shows before it accepts keys; a prompt typed too early is lost.
  sleep 3

  local first="LEAD: Use \$tmux-codex-worker (if unavailable, read $worker_skill). TASK=$task BRIEF=$brief DIR=$dir LEAD_PANE=$lead -- Go."
  for attempt in 1 2; do
    tmux send-keys -t "$s" -l "$first"; sleep 1; tmux send-keys -t "$s" Enter
    for _ in $(seq 30); do
      if [ -s "$wt/$dir/status" ] || busy "$s"; then echo "started $s ($task), lead pane $lead"; return 0; fi
      sleep 1
    done
    # Still in the box and idle: Enter alone may be enough.
    if pane "$s" | tail -8 | grep -qF "TASK=$task"; then
      tmux send-keys -t "$s" Enter; sleep 5
      if [ -s "$wt/$dir/status" ] || busy "$s"; then echo "started $s ($task), lead pane $lead"; return 0; fi
    fi
    echo "first prompt not taken (attempt $attempt); retrying" >&2
    tmux send-keys -t "$s" C-u
  done
  echo "Codex in $s did not start the task; look with: tmux attach -t $s" >&2; exit 1
}

stop() {
  local s=$1
  tmux has-session -t "=$s" 2>/dev/null || { echo "no session $s"; return 0; }
  tmux send-keys -t "$s" -l "/quit"; sleep 1; tmux send-keys -t "$s" Enter; sleep 2
  tmux kill-session -t "=$s" 2>/dev/null || true
  echo "stopped $s"
}

case ${1:-} in
  start) shift; [ $# -ge 4 ] || { sed -n '2,8p' "$0" >&2; exit 2; }; start "$@" ;;
  stop) shift; [ $# -eq 1 ] || { sed -n '2,8p' "$0" >&2; exit 2; }; stop "$1" ;;
  *) sed -n '2,8p' "$0" >&2; exit 2 ;;
esac
