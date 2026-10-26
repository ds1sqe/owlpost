#!/usr/bin/env bash
# Stream worker events for the lead's Monitor: one line per event.
# Usage: tcx-watch.sh "<worktree> ..." ["<session> ..."]
#   Emits: new codex messages (task, file, kind), status changes other than
#   WORKING, lead messages with no ack after TCX_ACK_SECONDS (default 300),
#   and lanes whose Codex stopped (usage limit, unknown command, crash).
# Bash on purpose: under zsh an unquoted $(ls) does not word-split and a
# loop silently misses files.
set -uo pipefail
[ $# -ge 1 ] || { sed -n '2,8p' "$0" >&2; exit 2; }
read -r -a trees <<<"$1"; read -r -a sessions <<<"${2:-}"
dir=${TCX_DIR:-tmp/tcx}; ack_after=${TCX_ACK_SECONDS:-300}
declare -A seen status warned nag
now() { date +%s; }
task_of() { basename "$1"; }
for wt in "${trees[@]}"; do
  d=$wt/$dir
  # Emitted names persist in watch-seen, so a re-armed watch still emits
  # messages that arrived while it was down; a first run starts from now.
  if [ -f "$d/watch-seen" ]; then
    while IFS= read -r n; do seen[$d/msg/$n]=1; done < "$d/watch-seen"
  elif [ -d "$d/msg" ]; then
    for f in "$d"/msg/*.md; do [ -e "$f" ] || continue; seen[$f]=1; basename "$f"; done > "$d/watch-seen"
  fi
  status[$wt]=$(cat "$wt/$dir/status" 2>/dev/null)
done
while true; do
  for wt in "${trees[@]}"; do
    d=$wt/$dir; t=$(task_of "$wt")
    [ -d "$d/msg" ] || continue
    touch "$d/watch"   # heartbeat: workers skip typing into the lead's pane
    for f in "$d"/msg/*.md; do
      [ -e "$f" ] || continue
      if [ -z "${seen[$f]:-}" ]; then
        seen[$f]=$(now); basename "$f" >> "$d/watch-seen"
        grep -q '^from: codex' "$f" && echo "$t msg $(basename "$f"): $(grep -m1 '^kind:' "$f")"
      fi
      # Lead message without an ack: say so once.
      if grep -q '^from: lead' "$f" && [ -z "${nag[$f]:-}" ]; then
        id=$(grep -m1 '^id:' "$f" | cut -d' ' -f2)
        if [ -z "$(grep -l "^re: $id" "$d"/msg/*.md 2>/dev/null | xargs -r grep -l '^kind: ack')" ]; then
          age=$(( $(now) - $(stat -c %Y "$f") ))
          [ $age -ge "$ack_after" ] && { echo "$t: no ack for lead msg $id after ${age}s; resend the wake-up"; nag[$f]=1; }
        else nag[$f]=1; fi
      fi
    done
    s=$(cat "$d/status" 2>/dev/null)
    if [ "$s" != "${status[$wt]:-}" ]; then
      case $s in WORKING*|"") ;; *) echo "$t status: $s" ;; esac
      status[$wt]=$s
    fi
  done
  for s in "${sessions[@]}"; do
    if tmux capture-pane -p -t "$s" 2>/dev/null | grep -v '^[[:space:]]*$' | tail -8 |
       grep -qiE "hit your usage limit|usage limit reached|Unknown command: LEAD|couldn.t start|invalid cwd"; then
      [ -z "${warned[$s]:-}" ] && { echo "$s: Codex stopped (limit, bad cwd or crash); look at the pane"; warned[$s]=1; }
    elif ! tmux has-session -t "=$s" 2>/dev/null; then
      [ -z "${warned[$s]:-}" ] && { echo "$s: session gone"; warned[$s]=1; }
    else unset "warned[$s]"; fi
  done
  sleep 5
done
