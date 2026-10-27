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

# tmux wake: the marker only into an empty box of a tcx-owned pane, once.
wk=tcxwk-$$
for x in a b; do tmux kill-session -t "=$wk$x" 2>/dev/null; done
tmux new-session -d -s "${wk}a" -x 120 -y 10 "bash -c 'echo \"› Ask Codex to do anything\"; exec cat'"
tmux new-session -d -s "${wk}b" -x 120 -y 10 "bash -c 'echo \"› human draft 0.5.5 is match with\"; exec cat'"
A add w8 kind=codex wake=tmux owner=tcx pane="${wk}a" epoch=0c0d0e0f
A add w9 kind=codex wake=tmux owner=tcx pane="${wk}b" epoch=0c0d0e0f
A add w10 kind=codex wake=tmux owner=human pane="${wk}a" epoch=0c0d0e0f
m8=$(send lead w8 note <<<"n8"); wake w8 >/dev/null
check "tmux wake types the marker" 'tmux capture-pane -p -t "=${wk}a:" | grep -qF "\\TCX{1:tcx:0c0d0e0f:$m8}XCT/"'
before=$(tmux capture-pane -p -t "=${wk}a:" | grep -c "TCX{1:tcx")
send lead w8 note <<<"n9" >/dev/null; wake w8 >/dev/null
check "a pending tmux wake is not typed again" '[ "$(tmux capture-pane -p -t "=${wk}a:" | grep -c "TCX{1:tcx")" -eq "$before" ]'
send lead w9 note <<<"n10" >/dev/null; wake w9 >/dev/null 2>&1; rc=$?
check "box with a draft: no keys, exit 3" '[ $rc -eq 3 ] && ! tmux capture-pane -p -t "=${wk}b:" | grep -q TCX'
send lead w10 note <<<"n11" >/dev/null; wake w10 >/dev/null 2>&1; rc=$?
check "human-owned pane: no keys, exit 3" '[ $rc -eq 3 ] && [ "$(tmux capture-pane -p -t "=${wk}a:" | grep -c "TCX{1:tcx")" -eq "$before" ]'
tmux new-session -d -s "${wk}c" -x 120 -y 12 "bash -c 'printf \"%s\\n\" \"• Working (5s • esc to interrupt)\" \"  ↳ \\\\TCX{1:tcx:0c0d0e0f:x}XCT/\" \"› Ask Codex to do anything\"; exec cat'"
A add w11 kind=codex wake=tmux owner=tcx pane="${wk}c" epoch=0c0d0e0f
send lead w11 note <<<"n12" >/dev/null; out=$(wake w11)
check "busy pane with a queued marker gets no second one" 'grep -q "already queued" <<<"$out" && [ "$(tmux capture-pane -p -t "=${wk}c:" | grep -c "TCX{")" -eq 1 ]'
tmux new-session -d -s "${wk}d" -x 120 -y 12 "bash -c 'printf \"%s\\n\" \"  ↳ \\\\TCX{1:tcx:0c0d0e0f:x}XCT/\" \"    shift+← edit last queued message\" \"› Ask Codex to do anything\"; exec cat'"
A add w12 kind=codex wake=tmux owner=tcx pane="${wk}d" epoch=0c0d0e0f
m12=$(send lead w12 note <<<"n13"); wake w12 >/dev/null
check "idle pane with a stuck queued marker gets a fresh one" 'tmux capture-pane -p -t "=${wk}d:" | grep -qF "\\TCX{1:tcx:0c0d0e0f:$m12}XCT/"'
for x in a b c d; do tmux kill-session -t "=$wk$x" 2>/dev/null; done

# tcx-codex.py: no server for a home is "nothing to act on" (exit 4), and
# tcx-lane.sh stop still stops a Codex lane whose home has no server.
python3 "$S/tcx-codex.py" "$TCX_ROOT/nohome" loaded >/dev/null 2>&1; rc=$?
check "tcx-codex: no server -> exit 4" '[ $rc -eq 4 ]'
python3 "$S/tcx-codex.py" >/dev/null 2>&1; rc=$?
check "tcx-codex: bad usage -> exit 2" '[ $rc -eq 2 ]'
A add w13 kind=codex wake=tmux owner=tcx state=ok thread=01a17749-a15e-7451-8311-800d5568469b codex_home="$TCX_ROOT/nohome"
out=$(bash "$S/tcx-lane.sh" stop w13 2>&1); rc=$?
check "stop with no server for its home succeeds" '[ $rc -eq 0 ] && grep -q "stopped w13" <<<"$out" && [ "$(A get w13 state)" = stopped ]'

# Supervisor, in its own root with fast clocks. The fake codex fails while
# codex.fail exists; notify-send is a stub so tests raise no desktop popups.
export TCX_ROOT=$TCX_ROOT/super; mkdir -p "$TCX_ROOT/bin"; log=$TCX_ROOT/codex.log
printf '#!/usr/bin/env bash\n[ -e %q ] && exit 1\necho "$*" >> %q\n' "$TCX_ROOT/codex.fail" "$log" > "$TCX_ROOT/bin/codex"
printf '#!/bin/sh\necho "$*" >> %q\n' "$TCX_ROOT/notified" > "$TCX_ROOT/bin/notify-send"; chmod +x "$TCX_ROOT/bin/"*
super() { PATH=$TCX_ROOT/bin:$PATH TCX_SUPER_TICK=1 TCX_SUSPECT=2 TCX_UNREACHABLE=4 TCX_REWAKE=1 TCX_JITTER=0 timeout "$1" bash "$S/tcx-super.sh"; }
sess=tcxtest-$$
trap 'rm -rf "${TCX_ROOT%/super}"; for x in a b c; do tmux kill-session -t "=$sess$x" 2>/dev/null; done' EXIT
fakepane() { tmux new-session -d -s "$1" -x 120 -y 10 "bash -c 'echo \"$2\"; exec cat'"; tmux set -t "=$1:" remain-on-exit on >/dev/null; }
fakepane "${sess}a" "› Ask Codex to do anything"
fakepane "${sess}b" "› human draft 0.5.5 is match with"
fakepane "${sess}c" "› Ask Codex to do anything"; tmux kill-session -t "=${sess}c"
A add boss kind=claude wake=monitor owner=human
for w in w3:a w4:b w5:c; do
  A add "${w%:*}" kind=codex wake=codex-queue thread=t owner=tcx pane="$sess${w#*:}" epoch=0a0b0c0d lead=boss
done
A add w6 kind=claude wake=monitor owner=human
touch "$TCX_ROOT/agents/boss/watch" "$TCX_ROOT/codex.fail"; touch -d '-60 sec' "$TCX_ROOT/agents/w6/watch"
m3=$(send boss w3 note <<<"n3"); send boss w4 note <<<"n4" >/dev/null; send boss w6 note <<<"n6" >/dev/null
# Background runs start from a subshell so this shell prints no job notices.
# Ticks slow down under load, so wait for the outcomes, not a fixed time.
sp=$( (super 40 > "$TCX_ROOT/super.out" 2>&1 & echo $!) )
sleep 1; second=$(super 2)
for _ in $(seq 60); do
  grep -q "w5: unreachable" "$TCX_ROOT/super.log" 2>/dev/null && grep -q "note to boss: w4: " "$TCX_ROOT/super.log" &&
    grep -q "alert w6: has unread" "$TCX_ROOT/super.log" && grep -q "typed wake for w3" "$TCX_ROOT/super.log" && break
  sleep 0.5
done
bash "$S/tcx-super.sh" stop >/dev/null; while kill -0 "$sp" 2>/dev/null; do sleep 0.5; done
slog=$(cat "$TCX_ROOT/super.log")
check "second supervisor exits at once" 'grep -q "already runs" <<<"$second"'
check "failed wake is logged" 'grep -q "wake w3 failed" <<<"$slog"'
check "marker typed into the empty tcx pane" 'tmux capture-pane -p -t "=${sess}a:" | grep -qF "\\TCX{1:tcx:0a0b0c0d:$m3}XCT/"'
check "pane with a draft: its lead gets a note" 'grep -q "note to boss: w4: has unread mail and no wake reaches it" <<<"$slog"'
check "and no keys" '! tmux capture-pane -p -t "=${sess}b:" | grep -q TCX'
# A slow tick may pass both thresholds at once, so suspect can be skipped.
check "dead pane ends unreachable" 'grep -q "note to boss: w5: unreachable" <<<"$slog"'
check "the lead gets those notes from tcx" '[ "$(grep -l "^from: tcx" "$TCX_ROOT"/agents/boss/inbox/*.md | xargs grep -l "w5: unreachable" | wc -l)" -eq 1 ]'
check "lead-less agent with stale watch gets an alert, no keys" 'grep -q "alert w6: has unread mail and no wake reaches it" <<<"$slog"'
check "one report per stuck message" '[ "$(grep -c "w4: has unread" <<<"$slog")" -eq 1 ]'
check "no desktop notification by default" '[ ! -e "$TCX_ROOT/notified" ]'

# Path keys are stored absolute, whatever cwd set them.
(cd "$TCX_ROOT" && A add wrel codex_home=.codex-home/ cwd=wt)
check "relative codex_home and cwd stored absolute" '[ "$(A get wrel codex_home)" = "$(realpath -m "$TCX_ROOT/.codex-home")" ] && [ "$(A get wrel cwd)" = "$(realpath -m "$TCX_ROOT/wt")" ]'

# install-codex.sh links into $CODEX_HOME by default, or every home given.
ih=$TCX_ROOT/ihome; mkdir -p "$ih/a" "$ih/b"
CODEX_HOME=$ih/a bash "$S/../../../install-codex.sh" >/dev/null
check "install defaults to CODEX_HOME" '[ -f "$ih/a/skills/tmux-codex/SKILL.md" ] && [ -f "$ih/a/skills/tmux-codex-worker/SKILL.md" ]'
bash "$S/../../../install-codex.sh" "$ih/b" "$ih/c" >/dev/null
check "install links every home given" '[ -L "$ih/b/skills/tmux-codex" ] && [ -L "$ih/c/skills/tmux-codex-worker" ]'

# Thread lookup from a fake rollout file.
ch=$TCX_ROOT/codexhome; mkdir -p "$ch/sessions/2026/10/26" "$TCX_ROOT/wtx"; wtx=$(cd "$TCX_ROOT/wtx" && pwd -P)
echo "{\"type\":\"session_meta\",\"payload\":{\"id\":\"x\",\"cwd\":\"$wtx\"}}" > "$ch/sessions/2026/10/26/rollout-2026-10-26T10-00-00-01a176d9-c9ed-7d11-af63-e1a3e74f39b3.jsonl"
# Non-matching rollouts listed after the match must not hide it (pipefail).
for k in 1 2 3 4; do echo '{"type":"session_meta","payload":{"cwd":"/elsewhere"}}' > "$ch/sessions/2026/10/26/rollout-2026-10-26T09-00-0$k-01a176d9-0000-0000-0000-00000000000$k.jsonl"; done
check "thread lookup by cwd" '[ "$(CODEX_HOME=$ch A thread "$wtx")" = 01a176d9-c9ed-7d11-af63-e1a3e74f39b3 ]'
check "no thread for another cwd" '! CODEX_HOME=$ch A thread "$TCX_ROOT" >/dev/null'

# Log filters.
out=$(bash "$S/tcx-log.sh" --agent w4)
check "log --agent filters" 'grep -q "boss -> w4 note" <<<"$out" && ! grep -q "w3" <<<"$out"'
send boss w3 note --task tk <<<"task note" >/dev/null
out=$(bash "$S/tcx-log.sh" --task tk --full)
check "log --task --full prints only that task" '[ "$(grep -c "^==> " <<<"$out")" -eq 1 ] && grep -q "task note" <<<"$out"'

# Lifecycle: no active lane -> exit after TCX_SUPER_IDLE; stop ends a run.
for x in boss w3 w4 w5 w6; do A set "$x" state=stopped; done
# Generous timeouts and waits: ticks slow down on a loaded machine.
TCX_SUPER_IDLE=1 super 90 >/dev/null; rc=$?
check "idle supervisor exits on its own" '[ $rc -eq 0 ] && grep -q "no active lane" "$TCX_ROOT/super.log"'
A add w7 kind=codex wake=codex-queue owner=tcx state=ok pane=
sp=$( (super 90 >/dev/null 2>&1 & echo $!) )
for _ in $(seq 60); do [ -s "$TCX_ROOT/super.pid" ] && break; sleep 0.5; done
check "stop ends a running supervisor" 'bash "$S/tcx-super.sh" stop | grep -q "stopped supervisor"'
sleep 1
check "and it is gone with its pid file" '! kill -0 $sp 2>/dev/null && [ ! -e "$TCX_ROOT/super.pid" ]'

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
