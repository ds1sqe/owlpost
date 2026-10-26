#!/usr/bin/env bash
# Print an agent's unread messages, oldest first, then mark them read.
# Usage: tcx-inbox.sh <agent> [--peek]
#   --peek prints without writing receipts. A receipt is written only after
#   its message was printed, so a crash in between means a re-read, never
#   a lost message. TCX_ROOT defaults to ~/.local/state/tcx.
set -euo pipefail
[ $# -ge 1 ] && [[ $1 =~ ^[a-z0-9][a-z0-9-]*$ ]] || { sed -n '2,6p' "$0" >&2; exit 2; }
agent=$1 peek=${2:-}
case $peek in ""|--peek) ;; *) sed -n '2,6p' "$0" >&2; exit 2 ;; esac
a=${TCX_ROOT:-$HOME/.local/state/tcx}/agents/$agent
[ -d "$a" ] || { echo "unknown agent: $agent" >&2; exit 2; }
mkdir -p "$a/inbox" "$a/receipts"
for f in "$a"/inbox/*.md; do
  [ -e "$f" ] || continue
  n=$(basename "$f" .md); id=${n#*-}
  [ -e "$a/receipts/$id" ] && continue
  echo "==> $(basename "$f")"
  cat "$f"
  [ -n "$peek" ] && continue
  date -u +%Y-%m-%dT%H:%M:%SZ > "$a/receipts/.$id.tmp"
  mv "$a/receipts/.$id.tmp" "$a/receipts/$id"
done
