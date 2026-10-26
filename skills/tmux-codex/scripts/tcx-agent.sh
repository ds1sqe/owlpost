#!/usr/bin/env bash
# Create, update or read an agent's registry record (agents/<name>/agent).
# Usage: tcx-agent.sh add <name> [key=value ...]   creates the agent if new
#        tcx-agent.sh set <name> key=value ...
#        tcx-agent.sh get <name> <key>
#   Keys tcx uses: kind (claude|codex), wake (codex-queue|monitor), state,
#   owner (tcx|human), pane, cwd, task, lead, codex_home, thread, epoch,
#   proven. TCX_ROOT defaults to ~/.local/state/tcx.
set -euo pipefail
usage() { sed -n '2,8p' "$0" >&2; exit 2; }
[ $# -ge 2 ] || usage
cmd=$1 name=$2; shift 2
[[ $name =~ ^[a-z0-9][a-z0-9-]*$ ]] || { echo "bad agent name: $name" >&2; exit 2; }
a=${TCX_ROOT:-$HOME/.local/state/tcx}/agents/$name
rec=$a/agent

put() {
  local kv k new
  new=$(cat "$rec" 2>/dev/null || true)
  for kv in "$@"; do
    [[ $kv =~ ^[a-z_]+=[^$'\n']*$ ]] || { echo "bad key=value: $kv" >&2; exit 2; }
    k=${kv%%=*}
    new=$(grep -v "^$k: " <<<"$new" || true)
    new+=$'\n'"$k: ${kv#*=}"
  done
  sed '/^$/d' <<<"$new" > "$rec.tmp" && mv "$rec.tmp" "$rec"
}

case $cmd in
  add) mkdir -p "$a/inbox" "$a/receipts"; touch "$rec"; [ $# -eq 0 ] || put "$@" ;;
  set) [ -f "$rec" ] || { echo "unknown agent: $name" >&2; exit 2; }; [ $# -gt 0 ] || usage; put "$@" ;;
  get) [ $# -eq 1 ] || usage; [ -f "$rec" ] || { echo "unknown agent: $name" >&2; exit 2; }
       sed -n "s/^$1: //p" "$rec" ;;
  *) usage ;;
esac
