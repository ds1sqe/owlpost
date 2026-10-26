#!/usr/bin/env bash
# Write one message into the recipient's inbox and print its id.
# Usage: tcx-msg.sh <from> <to> <kind> [--re ID] [--task T] [--refs R] < body
#   kind: hello hello-ack question answer fix rebase stop ack done blocked note
#   answer, ack and hello-ack need --re. refs: comma-separated, e.g.
#   "plan:auth,file:src/x.rs:12,commit:abc123". The recipient must exist
#   under TCX_ROOT (default ~/.local/state/tcx).
set -euo pipefail
usage() { sed -n '2,7p' "$0" >&2; exit 2; }
die() { echo "$*" >&2; exit 2; }
[ $# -ge 3 ] || usage
from=$1 to=$2 kind=$3; shift 3
re= task= refs=
while [ $# -gt 0 ]; do
  case $1 in --re) re=${2:-} ;; --task) task=${2:-} ;; --refs) refs=${2:-} ;; *) usage ;; esac
  shift 2 || usage
done
name_re='^[a-z0-9][a-z0-9-]*$'
[[ $from =~ $name_re ]] || die "bad agent name: $from"
[[ $to =~ $name_re ]] || die "bad agent name: $to"
[ -z "$task" ] || [[ $task =~ $name_re ]] || die "bad task name: $task"
case $kind in hello|hello-ack|question|answer|fix|rebase|stop|ack|done|blocked|note) ;;
  *) die "unknown kind: $kind" ;; esac
case $kind in answer|ack|hello-ack) [ -n "$re" ] || die "$kind needs --re" ;; esac
[ -z "$re" ] || [[ $re =~ ^[0-9a-f-]{36}$ ]] || die "bad --re id: $re"
root=${TCX_ROOT:-$HOME/.local/state/tcx}
[ -d "$root/agents/$to" ] || die "unknown agent: $to (no $root/agents/$to)"
body=$(cat)
[ -n "$body" ] || die "empty body"
id=$(cat /proc/sys/kernel/random/uuid 2>/dev/null || uuidgen | tr 'A-Z' 'a-z')
dir=$root/agents/$to/inbox
mkdir -p "$dir"
# Nanoseconds keep same-second sends in order. shortcut: BSD/macOS date
# has no %N and falls back to per-second order; use gdate if it matters.
name=$(date -u +%Y%m%dT%H%M%S.%N)-$id.md
refs=${refs#[}; refs=${refs%]}
{
  echo "---"
  echo "v: 3"
  echo "id: $id"
  echo "from: $from"
  echo "to: $to"
  [ -n "$task" ] && echo "task: $task"
  echo "kind: $kind"
  [ -n "$re" ] && echo "re: $re"
  [ -n "$refs" ] && echo "refs: [${refs//,/, }]"
  echo "---"
  printf '%s\n' "$body"
} > "$dir/.$name.tmp"
mv "$dir/.$name.tmp" "$dir/$name"
echo "$id"
