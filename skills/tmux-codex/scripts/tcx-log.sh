#!/usr/bin/env bash
# Show messages across every inbox, oldest first.
# Usage: tcx-log.sh [--task T] [--agent A] [--full] [-f]
#   One line each: <utc> <from> -> <to> <kind> <id8> [<task>] <first body line>
#   --agent A keeps messages from or to A. --full prints whole files (with
#   --task, the record a lead keeps at merge). -f follows new messages.
#   TCX_ROOT defaults to ~/.local/state/tcx.
set -uo pipefail
usage() { sed -n '2,7p' "$0" >&2; exit 2; }
task= agent= full= follow=
while [ $# -gt 0 ]; do
  case $1 in
    --task) task=${2:-}; shift ;; --agent) agent=${2:-}; shift ;;
    --full) full=1 ;; -f) follow=1 ;; *) usage ;;
  esac
  shift
done
root=${TCX_ROOT:-$HOME/.local/state/tcx}
declare -A shown

# Names start with the timestamp, so sorting basenames orders all inboxes.
files() {
  for f in "$root"/agents/*/inbox/*.md; do [ -e "$f" ] && printf '%s\t%s\n' "$(basename "$f")" "$f"; done |
    sort | cut -f2
}
show() {
  local f=$1 from to t
  from=$(sed -n '2,/^---$/{s/^from: //p}' "$f" | head -1)
  to=$(sed -n '2,/^---$/{s/^to: //p}' "$f" | head -1)
  t=$(sed -n '2,/^---$/{s/^task: //p}' "$f" | head -1)
  [ -z "$task" ] || [ "$t" = "$task" ] || return 0
  [ -z "$agent" ] || [ "$from" = "$agent" ] || [ "$to" = "$agent" ] || return 0
  if [ -n "$full" ]; then echo "==> $f"; cat "$f"; return; fi
  local n kind id ts body
  n=$(basename "$f" .md); ts=${n%%-*}; id=${n#*-}
  kind=$(sed -n '2,/^---$/{s/^kind: //p}' "$f" | head -1)
  body=$(sed '1,/^---$/d' "$f" | grep -m1 -v '^[[:space:]]*$')
  echo "${ts%%.*} $from -> $to $kind ${id:0:8}${t:+ [$t]} ${body:0:100}"
}

while true; do
  while read -r f; do
    [ -n "$f" ] && [ -z "${shown[$f]:-}" ] || continue
    shown[$f]=1; show "$f"
  done < <(files)
  [ -n "$follow" ] || exit 0
  sleep 2
done
