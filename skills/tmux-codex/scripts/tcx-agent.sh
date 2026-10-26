#!/usr/bin/env bash
# Create, update or read an agent's registry record (agents/<name>/agent).
# Usage: tcx-agent.sh add <name> [key=value ...]   creates the agent if new
#        tcx-agent.sh set <name> key=value ...
#        tcx-agent.sh get <name> <key>
#        tcx-agent.sh thread <cwd> [since-epoch]   newest Codex thread for cwd
#   Keys tcx uses: kind (claude|codex), wake (tmux|codex-queue|monitor), state,
#   owner (tcx|human), pane, cwd, task, lead, codex_home, thread, epoch,
#   proven. TCX_ROOT defaults to ~/.local/state/tcx.
set -euo pipefail
usage() { sed -n '2,9p' "$0" >&2; exit 2; }
[ $# -ge 2 ] || usage

# The first line of a Codex rollout file is session_meta with its cwd near
# the start; the line is huge, so piping it into grep -q dies of SIGPIPE.
if [ "$1" = thread ]; then
  # A live session keeps writing its rollout, so a day of mtime is plenty.
  cwd=$(cd "$2" && pwd -P) since=${3:-$(($(date +%s) - 86400))}
  f=$(find "${CODEX_HOME:-$HOME/.codex}/sessions" -name 'rollout-*.jsonl' -newermt "@$since" 2>/dev/null |
      while read -r r; do if [[ $(head -c 4096 "$r") == *"\"cwd\":\"$cwd\""* ]]; then echo "$r"; fi; done | sort | tail -1)
  [ -n "$f" ] || exit 1
  grep -oE '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.jsonl$' <<<"$f" | sed 's/\.jsonl$//'
  exit 0
fi
cmd=$1 name=$2; shift 2
[[ $name =~ ^[a-z0-9][a-z0-9-]*$ ]] || { echo "bad agent name: $name" >&2; exit 2; }
a=${TCX_ROOT:-$HOME/.local/state/tcx}/agents/$name
rec=$a/agent

put() {
  local kv k new
  new=$(cat "$rec" 2>/dev/null || true)
  for kv in "$@"; do
    [[ $kv =~ ^[a-z_]+=[^$'\n']*$ ]] || { echo "bad key=value: $kv" >&2; exit 2; }
    k=${kv%%=*} v=${kv#*=}
    # Paths are read later from other cwds, so store them absolute.
    case $k in codex_home|cwd) [ -z "$v" ] || v=$(realpath -m "$v") ;; esac
    new=$(grep -v "^$k: " <<<"$new" || true)
    new+=$'\n'"$k: $v"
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
