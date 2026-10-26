#!/usr/bin/env bash
# Self-checks for the scripts against a temporary worktree and a scratch
# tmux session. Usage: bash tests/run.sh
set -uo pipefail
S=$(cd "$(dirname "${BASH_SOURCE[0]}")/../skills/tmux-codex/scripts" && pwd)
tmp=$(mktemp -d); sess=tcxtest-$$
trap 'rm -rf "$tmp"; tmux kill-session -t "=$sess" 2>/dev/null' EXIT
fails=0
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; fails=$((fails + 1)); fi; }
wt=$tmp/wt; d=$wt/tmp/tcx; mkdir -p "$d/msg"
watch() { TCX_ACK_SECONDS=${TCX_ACK_SECONDS:-300} timeout 2 bash "$S/tcx-watch.sh" "$wt"; }
send() { bash "$S/tcx-msg.sh" "$wt" "$@"; }

# Same-second sends must not overwrite each other.
for i in $(seq 20); do send codex question <<<"q$i" >/dev/null; done
check "20 sends make 20 files" '[ "$(ls "$d/msg" | wc -l)" -eq 20 ]'

# First run starts from now; later runs catch up on what arrived meanwhile.
check "first watch run emits nothing old" '[ -z "$(watch)" ]'
new=$(send codex done <<<"finished")
out=$(watch)
check "re-armed watch emits the message sent while it was down" 'grep -q "$new" <<<"$out"'
check "and only that one" '[ "$(wc -l <<<"$out")" -eq 1 ]'
check "a third run emits nothing" '[ -z "$(watch)" ]'

# Only a kind: ack answers a lead message.
lead=$(send lead fix <<<"amend")
send codex question "$lead" <<<"which file?" >/dev/null
# Capture first: under pipefail, timeout's 124 would fail any pipeline.
out=$(TCX_ACK_SECONDS=0 watch)
check "non-ack reply still nags" 'grep -q "no ack for lead msg $lead" <<<"$out"'
send codex ack "$lead" <<<"amending" >/dev/null
out=$(TCX_ACK_SECONDS=0 watch)
check "ack stops the nag" '[ -n "$out" ] && ! grep -q "no ack for lead msg $lead" <<<"$out"'

# Worker -> lead wake types only while the lead's watch is not live.
tmux new-session -d -s "$sess" -x 120 -y 10 cat
pane() { tmux capture-pane -p -t "$sess"; }
touch "$d/watch"
(cd "$wt" && bash "$S/tcx-wake.sh" "$sess" fresh-id "CODEX t" >/dev/null)
check "live watch: nothing typed" '! pane | grep -q fresh-id'
touch -d '-60 sec' "$d/watch"
(cd "$wt" && bash "$S/tcx-wake.sh" "$sess" stale-id "CODEX t" >/dev/null)
check "stale watch: wake typed" 'pane | grep -q "CODEX t: msg stale-id"'
(cd "$wt" && bash "$S/tcx-wake.sh" "$sess" lead-id >/dev/null)
check "lead -> worker wake ignores the heartbeat" 'pane | grep -q "LEAD: msg lead-id"'

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
