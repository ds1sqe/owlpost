#!/usr/bin/env bash
# Wake a pane about one message file: types "<prefix>: msg <id>".
# Usage: tcx-wake.sh <pane> <id> [prefix]
#   prefix defaults to LEAD (lead -> worker). A worker waking the lead uses
#   "CODEX <task>", and is skipped while the lead's watch is live
#   (DIR/watch touched in the last 30 s; run from the worktree).
# While Codex works, Enter only fills its input box, so the line is queued
# with Tab; a line still queued when Codex goes idle is sent with Enter.
set -euo pipefail
[ $# -ge 2 ] || { sed -n '2,7p' "$0" >&2; exit 2; }
target=$1 id=$2 prefix=${3:-LEAD}
line="$prefix: msg $id"
tail_of() { tmux capture-pane -p -t "$target" 2>/dev/null | grep -v '^[[:space:]]*$' | tail -8 || true; }
# The lead's Monitor watch already delivers worker messages; typing into its
# pane would splice into whatever the user is typing there.
hb=${TCX_DIR:-tmp/tcx}/watch
if [ "$prefix" != LEAD ] && [ -e "$hb" ] && [ $(( $(date +%s) - $(stat -c %Y "$hb") )) -lt 30 ]; then
  echo "lead watch is live; not typing into $target"; exit 0
fi
tmux has-session -t "${target%%:*}" 2>/dev/null || { echo "no pane $target" >&2; exit 1; }

tmux send-keys -t "$target" -l "$line"
sleep 1   # a Tab or Enter sent right after typing is lost
if [ "$prefix" = LEAD ] && tail_of | grep -q 'esc to interrupt'; then
  tmux send-keys -t "$target" Tab
  sleep 2
  # Codex went idle in between: the queued line is not delivered until Enter.
  if ! tail_of | grep -q 'esc to interrupt' && tail_of | grep -qF "$line"; then
    tmux send-keys -t "$target" Enter
  fi
else
  tmux send-keys -t "$target" Enter
fi
echo "$line -> $target"
