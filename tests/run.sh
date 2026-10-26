#!/usr/bin/env bash
# Self-checks for the scripts against a temporary TCX_ROOT.
# Usage: bash tests/run.sh
set -uo pipefail
S=$(cd "$(dirname "${BASH_SOURCE[0]}")/../skills/tmux-codex/scripts" && pwd)
export TCX_ROOT; TCX_ROOT=$(mktemp -d)
trap 'rm -rf "$TCX_ROOT"' EXIT
fails=0
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; fails=$((fails + 1)); fi; }
mkdir -p "$TCX_ROOT"/agents/{lead,w1}
send() { bash "$S/tcx-msg.sh" "$@"; }
inbox() { bash "$S/tcx-inbox.sh" "$@"; }
files() { ls "$TCX_ROOT/agents/$1/inbox" 2>/dev/null | wc -l; }
# Capture first: under pipefail, timeout's 124 would fail any pipeline.
watch() { TCX_TICK=1 timeout 2 bash "$S/tcx-watch.sh" "$1"; }

# Validation: every bad call exits 2 and writes nothing.
bad() { send "$@" <<<"x" >/dev/null 2>&1; [ $? -eq 2 ]; }
check "bad sender name" 'bad Lead w1 note'
check "unknown kind" 'bad lead w1 shout'
check "answer without --re" 'bad lead w1 answer'
check "bad --re id" 'bad lead w1 answer --re abc'
check "unknown recipient" 'bad lead w2 note'
check "empty body" '! send lead w1 note </dev/null >/dev/null 2>&1'
check "nothing written by bad calls" '[ "$(files w1)" -eq 0 ]'

# Same-second sends must not overwrite each other.
for i in $(seq 20); do send lead w1 note <<<"n$i" >/dev/null; done
check "20 sends make 20 files" '[ "$(files w1)" -eq 20 ]'

# Unread, receipts, peek.
out=$(inbox w1 --peek)
check "peek shows all 20" '[ "$(grep -c "^==> " <<<"$out")" -eq 20 ]'
out=$(inbox w1)
check "read after peek still shows all 20 (no receipt from peek)" '[ "$(grep -c "^==> " <<<"$out")" -eq 20 ]'
check "second read shows nothing" '[ -z "$(inbox w1)" ]'

# Watch: reports unread at start, coalesces, does not repeat, heartbeat.
q1=$(send w1 lead question --task t1 <<<"which port?")
q2=$(send w1 lead blocked --task t1 <<<"no port")
out=$(watch lead)
check "watch reports both at start in one line" 'grep -qx "inbox lead: 2 new (w1 question ${q1:0:8}, w1 blocked ${q2:0:8})" <<<"$out"'
check "and does not repeat them" '[ "$(wc -l <<<"$out")" -eq 1 ]'
check "watch heartbeat touched" '[ -n "$(find "$TCX_ROOT/agents/lead/watch" -newermt "-5 sec")" ]'
inbox lead >/dev/null
check "read messages are not reported" '[ -z "$(watch lead)" ]'

# Integration smoke: question -> answer -> ack through inboxes only.
q=$(send w1 lead question --task t1 --refs "plan:t1,file:src/a.rs:40" <<<"port 4700 or 4701?")
got=$(inbox lead)
check "lead reads the question" 'grep -q "port 4700 or 4701?" <<<"$got" && grep -q "^refs: \[plan:t1, file:src/a.rs:40\]" <<<"$got"'
a=$(send lead w1 answer --task t1 --re "$q" <<<"Use 4700.")
got=$(inbox w1)
check "worker reads the answer with re" 'grep -q "^re: $q" <<<"$got" && grep -q "Use 4700." <<<"$got"'
send w1 lead ack --task t1 --re "$a" <<<"switching to 4700" >/dev/null
got=$(inbox lead)
check "lead reads the ack" 'grep -q "^kind: ack" <<<"$got" && grep -q "^re: $a" <<<"$got"'

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
