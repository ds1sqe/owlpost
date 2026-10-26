#!/usr/bin/env bash
# Stream inbox events for one agent; run it under Claude Code's Monitor.
# Usage: tcx-watch.sh <agent>
#   Each tick with new unread messages prints one line:
#     inbox <agent>: 2 new (emcreal question ca9fdd23, perfsys ack 1bca814c)
#   Unread messages already there at start are reported too, so a re-armed
#   watch catches up. The line is only a wake-up: read with tcx-inbox.sh.
#   Touches agents/<agent>/watch every tick as a liveness heartbeat.
#   Env: TCX_ROOT (default ~/.local/state/tcx), TCX_TICK seconds (default 5).
# Bash on purpose: under zsh an unquoted $(ls) does not word-split and a
# loop silently misses files.
set -uo pipefail
[ $# -eq 1 ] && [[ $1 =~ ^[a-z0-9][a-z0-9-]*$ ]] || { sed -n '2,9p' "$0" >&2; exit 2; }
agent=$1
a=${TCX_ROOT:-$HOME/.local/state/tcx}/agents/$agent
[ -d "$a" ] || { echo "unknown agent: $agent" >&2; exit 2; }
mkdir -p "$a/inbox" "$a/receipts"
declare -A told
while true; do
  touch "$a/watch"
  new=()
  for f in "$a"/inbox/*.md; do
    [ -e "$f" ] || continue
    n=$(basename "$f" .md); id=${n#*-}
    [ -e "$a/receipts/$id" ] || [ -n "${told[$id]:-}" ] && continue
    told[$id]=1
    from=$(grep -m1 '^from:' "$f" | cut -d' ' -f2)
    kind=$(grep -m1 '^kind:' "$f" | cut -d' ' -f2)
    new+=("$from $kind ${id:0:8}")
  done
  if [ ${#new[@]} -gt 0 ]; then
    list=$(printf '%s, ' "${new[@]}")
    echo "inbox $agent: ${#new[@]} new (${list%, })"
  fi
  sleep "${TCX_TICK:-5}"
done
