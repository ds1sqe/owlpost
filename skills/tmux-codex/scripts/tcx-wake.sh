#!/usr/bin/env bash
# Wake an agent about its unread messages ("inbox dirty"; never content).
# Usage: tcx-wake.sh <agent>
#   wake=tmux (Codex default): types \TCX{1:tcx:<epoch>:<uuid>}XCT/ into
#   the agent's tcx-owned pane, only when its input box is empty (Tab
#   queues it while Codex works); exit 3 if the box holds text.
#   wake=codex-queue: codex queue into the agent's thread (its codex_home).
#   The shared Codex server keeps a thread loaded after its TUI is gone,
#   so a stopped lane's old thread can still run queued wakes; opt-in only.
#   For both: no wake while the previous one is unconsumed (no receipt
#   since) and younger than TCX_WAKE_GAP seconds (default 120): the agent
#   reads its whole inbox when that wake lands.
#   wake=monitor: the agent's own watch delivers; exit 3 if its heartbeat
#   is older than 30 s (nothing woke it).
#   Exit 0 woken, pending or nothing to do; 1 transport failed; 3 not
#   delivered.
set -euo pipefail
[ $# -eq 1 ] || { sed -n '2,16p' "$0" >&2; exit 2; }
S=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
agent=$1
a=${TCX_ROOT:-$HOME/.local/state/tcx}/agents/$agent
get() { bash "$S/tcx-agent.sh" get "$agent" "$1"; }
[ -f "$a/agent" ] || { echo "unknown agent: $agent" >&2; exit 2; }
mtime() { stat -c %Y "$1" 2>/dev/null || echo 0; }
now=$(date +%s)

unread=() oldest=
for f in "$a"/inbox/*.md; do
  [ -e "$f" ] || continue
  n=$(basename "$f" .md); id=${n#*-}
  [ -e "$a/receipts/$id" ] && continue
  oldest=${oldest:-$id}
  unread+=("$(grep -m1 '^from:' "$f" | cut -d' ' -f2) $(grep -m1 '^kind:' "$f" | cut -d' ' -f2) ${id:0:8}")
done
[ ${#unread[@]} -gt 0 ] || { echo "$agent: nothing unread"; exit 0; }
list=$(printf '%s, ' "${unread[@]}")
line="TCX: inbox $agent has ${#unread[@]} unread (${list%, })"
record() { echo "$now $1" > "$a/wake"; }
# The wake file is written before sending, so a reader faster than the
# transport still counts as having consumed it.
pending() {
  [ -e "$a/wake" ] && ! [ "$a/receipts" -nt "$a/wake" ] && [ $((now - $(mtime "$a/wake"))) -lt "${TCX_WAKE_GAP:-120}" ] &&
    { echo "$agent: previous wake still pending"; exit 0; }
  return 0
}
# TCX_WAKE_VIA overrides the recorded transport (the supervisor's fallback).
case ${TCX_WAKE_VIA:-$(get wake)} in
  tmux)
    pending
    pane=$(get pane)
    [ -n "$pane" ] && [ "$(get owner)" = tcx ] || { echo "$agent: no tcx-owned pane to type into" >&2; exit 3; }
    full=$(tmux capture-pane -p -t "=$pane:" 2>/dev/null | grep -v '^[[:space:]]*$')
    p=$(tail -8 <<<"$full")
    # shortcut: the empty box is recognized by Codex's placeholder text;
    # recheck it when Codex changes its input box.
    grep -q '^› Ask Codex' <<<"$p" || { echo "$agent: input box not empty or pane gone; not typing" >&2; exit 3; }
    busy=; grep -q 'esc to interrupt' <<<"$p" && busy=1
    # While Codex works, one queued marker is enough: it runs when the turn
    # ends and the worker reads its whole inbox. When Codex is idle, a
    # queued marker is stuck (a turn that failed, e.g. on 429, leaves its
    # queue unsent), so type and submit a fresh one.
    [ -n "$busy" ] && grep -qF '↳ \TCX{' <<<"$full" && { echo "$agent: a wake is already queued"; exit 0; }
    record tmux
    tmux send-keys -t "=$pane:" -l "\\TCX{1:tcx:$(get epoch):$oldest}XCT/"
    sleep 1   # a Tab or Enter sent right after typing is lost
    if [ -n "$busy" ]; then tmux send-keys -t "=$pane:" Tab
    else tmux send-keys -t "=$pane:" Enter; fi
    echo "$line -> typed into $pane" ;;
  codex-queue)
    pending
    thread=$(get thread) home=$(get codex_home)
    [ -n "$thread" ] || { echo "$agent: no thread recorded" >&2; exit 1; }
    record codex-queue
    if CODEX_HOME=${home:-$HOME/.codex} codex queue --thread "$thread" --message "$line" >/dev/null; then
      echo "$line -> codex queue $thread"
    else
      rm -f "$a/wake"; echo "$agent: codex queue failed" >&2; exit 1
    fi ;;
  monitor)
    if [ $((now - $(mtime "$a/watch"))) -lt 30 ]; then
      record monitor; echo "$agent: its watch delivers ($line)"
    else
      echo "$agent: watch not running; nothing woke it" >&2; exit 3
    fi ;;
  *) echo "$agent: no wake transport recorded" >&2; exit 3 ;;
esac
