#!/usr/bin/env bash
# Write one protocol message file and print its id.
# Usage: tcx-msg.sh <worktree> <from> <kind> [re-id] [refs] < body
#   from: lead | codex
#   refs: comma-separated, e.g. "plan:auth,file:src/x.rs:12,commit:abc123"
#   TCX_DIR (default tmp/tcx) is the exchange directory inside the worktree.
set -euo pipefail
[ $# -ge 3 ] || { sed -n '2,6p' "$0" >&2; exit 2; }
worktree=$1 from=$2 kind=$3 re=${4:-} refs=${5:-}
case $from in lead|codex) ;; *) echo "from must be lead or codex" >&2; exit 2 ;; esac
case $kind in question|answer|fix|rebase|stop|ack|done|blocked) ;;
  *) echo "unknown kind: $kind" >&2; exit 2 ;; esac
case $kind in answer|ack) [ -n "$re" ] || { echo "$kind needs a re id" >&2; exit 2; } ;; esac
[ -d "$worktree" ] || { echo "no such worktree: $worktree" >&2; exit 2; }
dir=$worktree/${TCX_DIR:-tmp/tcx}/msg
mkdir -p "$dir"
id=$(cat /proc/sys/kernel/random/uuid 2>/dev/null || uuidgen | tr 'A-Z' 'a-z')
name=$(date -u +%Y%m%dT%H%M%S)-${id:0:4}.md
body=$(cat)
[ -n "$body" ] || { echo "empty body" >&2; exit 2; }
refs=${refs#[}; refs=${refs%]}
{
  echo "---"
  echo "id: $id"
  echo "from: $from"
  echo "kind: $kind"
  [ -n "$re" ] && echo "re: $re"
  [ -n "$refs" ] && echo "refs: [${refs//,/, }]"
  echo "---"
  printf '%s\n' "$body"
} > "$dir/.$name.tmp"
mv "$dir/.$name.tmp" "$dir/$name"
echo "$id"
