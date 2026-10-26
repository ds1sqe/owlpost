#!/usr/bin/env bash
# Watchdog for every agent under TCX_ROOT: health, re-wakes, fallback.
# Usage: tcx-super.sh        (one per TCX_ROOT; tcx-lane.sh start launches it)
#        tcx-super.sh stop
#   It exits on its own after TCX_SUPER_IDLE s with no active lane (an
#   owner: tcx agent in state starting or ok).
#   Each tick, for every agent not stopped:
#   - health, measured from outside: Codex: its tcx pane exists and Codex
#     still runs in it; Claude: its watch heartbeat is under 30 s old.
#     Failing for TCX_SUSPECT s -> suspect, TCX_UNREACHABLE s ->
#     unreachable; changes go to the agent's lead as a note from tcx, or
#     as an alert when it has no lead.
#   - mail unread for TCX_REWAKE s: tcx-wake.sh again, backoff doubling to
#     600 s plus jitter. After two unanswered wakes, one failed wake, or
#     when unreachable: fallback.
#   - fallback: a Codex agent in a tcx-owned pane with an empty input box
#     gets \TCX{1:tcx:<epoch>:<uuid>}XCT/ typed; otherwise one note per
#     stuck message goes to its lead, or an alert (tmux display-message on
#     that agent's own session; notify-send with TCX_NOTIFY=1) when it has
#     no lead. Never keys.
#   Events print to stdout and append to $TCX_ROOT/super.log.
#   Env (seconds): TCX_SUPER_TICK 10, TCX_SUSPECT 30, TCX_UNREACHABLE 120,
#   TCX_REWAKE 60, TCX_JITTER 10, TCX_SUPER_IDLE 300.
set -uo pipefail
S=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=${TCX_ROOT:-$HOME/.local/state/tcx}; export TCX_ROOT=$root
mkdir -p "$root/agents"
if [ "${1:-}" = stop ]; then
  pid=$(cat "$root/super.pid" 2>/dev/null) && kill "$pid" 2>/dev/null && { echo "stopped supervisor $pid"; exit 0; }
  echo "no supervisor for $root"; exit 0
fi
exec 9>"$root/super.lock"
flock -n 9 || { echo "a supervisor already runs for $root"; exit 0; }
echo $$ > "$root/super.pid"
trap 'rm -f "$root/super.pid"' EXIT
tick=${TCX_SUPER_TICK:-10} suspect=${TCX_SUSPECT:-30} unreach=${TCX_UNREACHABLE:-120}
rewake=${TCX_REWAKE:-60} jitter=${TCX_JITTER:-10} idle=${TCX_SUPER_IDLE:-300}
idle_since=$(date +%s)
declare -A failsince attempts nextwake lastwake reported

log() { echo "$(date -u +%FT%TZ) $*" | tee -a "$root/super.log"; }
get() { bash "$S/tcx-agent.sh" get "$1" "$2" 2>/dev/null; }
mtime() { stat -c %Y "$1" 2>/dev/null || echo 0; }
pane_text() { tmux capture-pane -p -t "=$1:" 2>/dev/null | grep -v '^[[:space:]]*$' | tail -8; }

alive() {
  local n=$1 pane
  pane=$(get "$n" pane)
  case $(get "$n" kind) in
    codex) [ -z "$pane" ] || [ "$(tmux display -p -t "=$pane:" '#{pane_dead}' 2>/dev/null)" = 0 ] ;;
    *) [ $(($(date +%s) - $(mtime "$root/agents/$n/watch"))) -lt 30 ] ;;
  esac
}

# Shown only on terminals viewing the agent's own session; a bare
# display-message lands on whatever terminal was used last. Desktop
# notifications only with TCX_NOTIFY=1.
alert() {
  local n=$1 msg="tcx: $1: $2" pane sess c
  pane=$(get "$n" pane)
  if [ -n "$pane" ] && sess=$(tmux display -p -t "$pane" '#{session_name}' 2>/dev/null); then
    for c in $(tmux list-clients -t "=$sess" -F '#{client_name}' 2>/dev/null); do
      tmux display-message -c "$c" -d 15000 "$msg" 2>/dev/null
    done
  fi
  [ "${TCX_NOTIFY:-0}" = 1 ] && command -v notify-send >/dev/null && notify-send tcx "$msg" 2>/dev/null
  log "alert $n: $2"
}

# Tell whoever manages $1; an agent without a lead can only be alerted.
tell() {
  local n=$1 msg=$2 lead
  lead=$(get "$n" lead)
  if [ -n "$lead" ] && [ -f "$root/agents/$lead/agent" ]; then
    bash "$S/tcx-msg.sh" tcx "$lead" note --task "$(get "$n" task)" <<<"$n: $msg" >/dev/null
    bash "$S/tcx-wake.sh" "$lead" >/dev/null 2>&1
    log "note to $lead: $n: $msg"
  else
    alert "$n" "$msg"
  fi
}

# One report per stuck message, not one per retry.
trouble() {
  local n=$1 id=$2 msg=$3
  [ "${reported[$n]:-}" = "$id" ] && return
  reported[$n]=$id
  tell "$n" "$msg"
}

oldest_unread() {   # prints "<mtime> <id>" of the oldest unread message
  local a=$root/agents/$1 f n id
  for f in "$a"/inbox/*.md; do
    [ -e "$f" ] || continue
    n=$(basename "$f" .md); id=${n#*-}
    [ -e "$a/receipts/$id" ] || { echo "$(mtime "$f") $id"; return; }
  done
}

fallback() {
  local n=$1 id=$2 pane epoch p
  pane=$(get "$n" pane) epoch=$(get "$n" epoch)
  if [ "$(get "$n" kind)" != codex ] || [ "$(get "$n" owner)" != tcx ] || [ -z "$pane" ] || [ -z "$epoch" ]; then
    trouble "$n" "$id" "has unread mail and no wake reaches it; look at its pane"; return
  fi
  p=$(pane_text "$pane")
  # shortcut: the empty box is recognized by Codex's placeholder text;
  # recheck it when Codex changes its input box.
  if ! grep -q '^› Ask Codex' <<<"$p"; then
    trouble "$n" "$id" "has unread mail, its wake failed, and its input box is not empty"; return
  fi
  tmux send-keys -t "=$pane:" -l "\\TCX{1:tcx:$epoch:$id}XCT/"
  sleep 1   # a Tab or Enter sent right after typing is lost
  if grep -q 'esc to interrupt' <<<"$p"; then tmux send-keys -t "=$pane:" Tab
  else tmux send-keys -t "=$pane:" Enter; fi
  log "typed marker into $pane for $n ($id)"
}

while true; do
  now=$(date +%s) lanes=0
  for rec in "$root"/agents/*/agent; do
    [ -e "$rec" ] || continue
    n=$(basename "$(dirname "$rec")")
    st=$(get "$n" state)
    [ "$st" = stopped ] && continue
    [ "$(get "$n" owner)" = tcx ] && case $st in starting|ok) lanes=$((lanes + 1)) ;; esac
    a=$root/agents/$n

    # Health.
    h=$(get "$n" health)
    if alive "$n"; then
      unset "failsince[$n]"
      if [ -n "$h" ] && [ "$h" != ok ]; then
        bash "$S/tcx-agent.sh" set "$n" health=ok; tell "$n" "recovered (was $h)"
      fi
      h=ok
    else
      failsince[$n]=${failsince[$n]:-$now}
      down=$((now - failsince[$n])) new=$h
      [ "$down" -ge "$suspect" ] && new=suspect
      [ "$down" -ge "$unreach" ] && new=unreachable
      if [ "$new" != "$h" ]; then
        bash "$S/tcx-agent.sh" set "$n" health="$new"; h=$new
        # A Monitor re-arm gap looks like suspect; bother a lead-less agent's
        # human only when it is unreachable.
        if [ "$new" = suspect ] && [ -z "$(get "$n" lead)" ]; then log "$n: suspect (no liveness for ${down}s)"
        else tell "$n" "$new (no liveness for ${down}s)"; fi
      fi
    fi

    # Mail.
    read -r since id <<<"$(oldest_unread "$n")"
    [ -n "${id:-}" ] || { attempts[$n]=0; continue; }
    [ $((now - since)) -ge "$rewake" ] || continue
    [ "$now" -ge "${nextwake[$n]:-0}" ] || continue
    [ "$(mtime "$a/receipts")" -gt "${lastwake[$n]:-0}" ] && attempts[$n]=0
    if [ "${attempts[$n]:-0}" -ge 2 ] || [ "$h" = unreachable ]; then
      fallback "$n" "$id"
    elif TCX_WAKE_GAP=0 bash "$S/tcx-wake.sh" "$n" >/dev/null 2>&1; then
      log "re-woke $n"
    else
      # A failed transport goes straight to the fallback on the next tick.
      log "wake $n failed"; attempts[$n]=2; lastwake[$n]=$now; nextwake[$n]=0; continue
    fi
    attempts[$n]=$((${attempts[$n]:-0} + 1)); lastwake[$n]=$now
    delay=$((rewake << attempts[$n])); [ "$delay" -gt 600 ] && delay=600
    nextwake[$n]=$((now + delay + (jitter > 0 ? RANDOM % jitter : 0)))
  done
  if [ "$lanes" -gt 0 ]; then idle_since=$now
  elif [ $((now - idle_since)) -ge "$idle" ]; then log "no active lane for ${idle}s; exiting"; exit 0; fi
  sleep "$tick"
done
