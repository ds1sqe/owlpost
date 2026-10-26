#!/usr/bin/env bash
# Wake an agent about its unread messages ("inbox dirty"; never content).
# Usage: tcx-wake.sh <agent>
#   wake=codex-queue: codex queue into the agent's thread (its codex_home);
#   no wake while the previous one is unconsumed (no receipt since) and
#   younger than TCX_WAKE_GAP seconds (default 120): the agent reads its
#   whole inbox when that wake lands.
#   wake=monitor: the agent's own watch delivers; exit 3 if its heartbeat
#   is older than 30 s (nothing woke it).
#   Exit 0 woken, pending or nothing to do; 1 transport failed; 3 not
#   delivered.
set -euo pipefail
[ $# -eq 1 ] || { sed -n '2,11p' "$0" >&2; exit 2; }
S=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
agent=$1
a=${TCX_ROOT:-$HOME/.local/state/tcx}/agents/$agent
get() { bash "$S/tcx-agent.sh" get "$agent" "$1"; }
[ -f "$a/agent" ] || { echo "unknown agent: $agent" >&2; exit 2; }
mtime() { stat -c %Y "$1" 2>/dev/null || echo 0; }
now=$(date +%s)

unread=()
for f in "$a"/inbox/*.md; do
  [ -e "$f" ] || continue
  n=$(basename "$f" .md); id=${n#*-}
  [ -e "$a/receipts/$id" ] && continue
  unread+=("$(grep -m1 '^from:' "$f" | cut -d' ' -f2) $(grep -m1 '^kind:' "$f" | cut -d' ' -f2) ${id:0:8}")
done
[ ${#unread[@]} -gt 0 ] || { echo "$agent: nothing unread"; exit 0; }
list=$(printf '%s, ' "${unread[@]}")
line="TCX: inbox $agent has ${#unread[@]} unread (${list%, })"
record() { echo "$now $1" > "$a/wake"; }
case $(get wake) in
  codex-queue)
    # The wake file is written before sending, so a reader faster than the
    # transport still counts as having consumed it.
    if [ -e "$a/wake" ] && ! [ "$a/receipts" -nt "$a/wake" ] && [ $((now - $(mtime "$a/wake"))) -lt "${TCX_WAKE_GAP:-120}" ]; then
      echo "$agent: previous wake still pending"; exit 0
    fi
    thread=$(get thread) home=$(get codex_home)
    [ -n "$thread" ] || { echo "$agent: no thread recorded" >&2; exit 1; }
    record codex-queue
    if CODEX_HOME=${home:-$HOME/.codex} codex queue --thread "$thread" --message "$line" >/dev/null; then
      echo "$line -> codex queue $thread"
    else
      rm -f "$a/wake"; echo "$agent: codex queue failed" >&2; exit 1
    fi ;;
  monitor)
    if [ $((now - $(mtime "$a/watch"))) -lt 30 ]; then
      record monitor; echo "$agent: its watch delivers ($line)"
    else
      echo "$agent: watch not running; nothing woke it" >&2; exit 3
    fi ;;
  *) echo "$agent: no wake transport recorded" >&2; exit 3 ;;
esac
