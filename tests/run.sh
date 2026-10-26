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

# Agent records.
A() { bash "$S/tcx-agent.sh" "$@"; }
A add w2 kind=codex wake=codex-queue thread=t-1 pane=
A set w2 thread=t-2 epoch=0a1b2c3d
check "record round-trip" '[ "$(A get w2 thread)" = t-2 ] && [ "$(A get w2 epoch)" = 0a1b2c3d ] && [ "$(A get w2 kind)" = codex ]'
check "empty value kept as empty" '[ -z "$(A get w2 pane)" ] && grep -qx "pane: " "$TCX_ROOT/agents/w2/agent"'
check "bad key rejected" '! A set w2 "Bad=1" 2>/dev/null'

# Wake: one queue call for a burst, again after a read; fake codex on PATH.
mkdir -p "$TCX_ROOT/bin"; log=$TCX_ROOT/codex.log
printf '#!/usr/bin/env bash\necho "CODEX_HOME=$CODEX_HOME $*" >> %q\n' "$log" > "$TCX_ROOT/bin/codex"; chmod +x "$TCX_ROOT/bin/codex"
wake() { PATH=$TCX_ROOT/bin:$PATH bash "$S/tcx-wake.sh" "$@"; }
A set w2 codex_home=/h2
check "nothing unread: no call" 'wake w2 >/dev/null && [ ! -e "$log" ]'
m1=$(send lead w2 answer --re "$q" <<<"a1"); wake w2 >/dev/null
send lead w2 note <<<"n1" >/dev/null; wake w2 >/dev/null
check "burst makes one queue call" '[ "$(wc -l <"$log")" -eq 1 ]'
check "queue call names the thread and home" 'grep -q "^CODEX_HOME=/h2 queue --thread t-2 --message TCX: inbox w2 has 1 unread (lead answer ${m1:0:8})" "$log"'
inbox w2 >/dev/null; send lead w2 note <<<"n2" >/dev/null; wake w2 >/dev/null
check "wakes again after a read" '[ "$(wc -l <"$log")" -eq 2 ]'
check "monitor agent with stale watch exits 3" 'send w1 lead note <<<"x" >/dev/null; A add lead kind=claude wake=monitor; touch -d "-60 sec" "$TCX_ROOT/agents/lead/watch"; wake lead >/dev/null 2>&1; [ $? -eq 3 ]'
touch "$TCX_ROOT/agents/lead/watch"
check "monitor agent with live watch exits 0" 'wake lead >/dev/null'

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
