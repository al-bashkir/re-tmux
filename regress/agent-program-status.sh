#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 ignores the OSC 7501 reports and does
# not answer the query.
#
# A program tells its state with OSC 7501 (the Program Status protocol): "state=working",
# "state=done:app=NAME" and so on, "state=clear" takes the state away. The state is reported, so
# output and bells do not change it. The query "OSC 7501 ; ?" gets the same reply, with the
# terminator of the query. The record of a program goes when the program ends and the shell is in
# front again. A done state becomes idle when a client shows the pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$D/prog.sh" "$D/ask.sh" "$D/done" "$D/reply.bel" "$D/reply.st" "$D/stop"
	rmdir "$D"
}
fail() { echo "$1"; cleanup; exit 1; }

# prog.sh PAIRS STOPFILE: write a report, then wait until the file exists.
cat >"$D/prog.sh" <<'EOF'
printf '\033]7501;%s\033\\' "$1"
while [ ! -e "$2" ]; do sleep 0.1; done
EOF
# ask.sh FILE KIND: send the query, with the terminator BEL or ST, and save the reply.
cat >"$D/ask.sh" <<'EOF'
stty raw -echo
if [ "$2" = st ]; then
	printf '\033]7501;?\033\\'
	n=10
else
	printf '\033]7501;?\007'
	n=9
fi
dd bs=1 count=$n of="$1" 2>/dev/null
EOF

stop_server $TMUX

# state PANE: the value of pane_agent_state.
state() { $TMUX display -p -t"$1" '#{pane_agent_state}'; }

# wait_state PANE STATE: wait (at most about 15 s) until the pane has the state.
wait_state() {
	n=0
	while [ "$(state "$1")" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "pane $1 has state '$(state "$1")', not '$2'"
		sleep 0.05
	done
}

# No client is attached, so no pane is seen.
$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set -g status off || fail "set failed"
$TMUX set-hook -g @agent-done "run-shell 'echo #{hook_agent_name} #{hook_agent_state} >>$D/done'" ||
	fail "set-hook failed"
P=$($TMUX neww -d -P -F '#{pane_id}' sh) || fail "neww failed"
[ "$(state $P)" = "" ] || fail "a new pane has a state"

# osc PAIRS: the shell of pane P writes a report. When the line "markN" shows, the server has read
# the report.
mark=0
osc() {
	mark=$((mark + 1))
	$TMUX send-keys -t$P "printf '\\033]7501;$1\\033\\\\'; echo mark$mark" Enter
	n=0
	while ! $TMUX capture-pane -p -t$P | grep -qx "mark$mark"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "the shell did not write mark$mark"
		sleep 0.05
	done
}

osc "state=working:app=myapp"
[ "$(state $P)" = "working" ] || fail "working: got '$(state $P)'"

# Reports that are not valid change nothing: an unknown state, a child record (id), no state, a
# key that is not a word of lower case letters.
osc "state=bogus"
[ "$(state $P)" = "working" ] || fail "an unknown state: got '$(state $P)'"
osc "state=idle:id=child"
[ "$(state $P)" = "working" ] || fail "an id: got '$(state $P)'"
osc "app=myapp"
[ "$(state $P)" = "working" ] || fail "no state: got '$(state $P)'"
osc "State=idle"
[ "$(state $P)" = "working" ] || fail "a bad key: got '$(state $P)'"

# Spaces around keys and values go, and the last of a repeated key wins. Unknown keys are ignored.
osc " state = idle : state = blocked : kind = permission : progress = 5 "
[ "$(state $P)" = "blocked" ] || fail "blocked: got '$(state $P)'"
osc "state=idle:app=myapp"
[ "$(state $P)" = "idle" ] || fail "idle: got '$(state $P)'"

# A bell does not change the state of a program that reports.
$TMUX send-keys -t$P "printf '\\007'" Enter
osc "state=idle"
[ "$(state $P)" = "idle" ] || fail "a bell changed the state to '$(state $P)'"

# Done: nobody sees the pane, so the event @agent-done runs, once, with the name of the program.
osc "state=done:app=myapp"
[ "$(state $P)" = "done" ] || fail "done: got '$(state $P)'"
n=0
while [ ! -s "$D/done" ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "@agent-done did not run"
	sleep 0.05
done
# Error is done too, but the state did not change, so there is no new notice. This is a check that
# nothing happens: it waits for a time.
osc "state=error"
sleep 1
[ "$(cat "$D/done")" = "myapp done" ] || fail "the event got '$(cat "$D/done")'"

# A client shows the pane: the done program is idle now, as a guessed agent would be.
$TMUX2 new -d -x80 -y24 "$TMUX attach -t$P" || fail "the outer client did not start"
wait_state $P idle
stop_server $TMUX2

# Clear takes the state away.
osc "state=clear"
[ "$(state $P)" = "" ] || fail "clear: got '$(state $P)'"

# A program that is not the shell: when it ends and the shell is in front again, the state goes.
$TMUX send-keys -t$P "sh '$D/prog.sh' state=working:app=other '$D/stop'" Enter
wait_state $P working
touch "$D/stop"
wait_state $P ""

# The query gets the same text back, with the terminator of the query.
$TMUX neww -d "sh '$D/ask.sh' '$D/reply.bel' bel" || fail "neww failed"
$TMUX neww -d "sh '$D/ask.sh' '$D/reply.st' st" || fail "neww failed"
n=0
while [ ! -s "$D/reply.bel" ] || [ ! -s "$D/reply.st" ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the query got no reply"
	sleep 0.05
done
got=$(od -An -tx1 "$D/reply.bel" | tr -d ' \n')
[ "$got" = "1b5d373530313b3f07" ] || fail "the reply to a BEL query is '$got'"
got=$(od -An -tx1 "$D/reply.st" | tr -d ' \n')
[ "$got" = "1b5d373530313b3f1b5c" ] || fail "the reply to an ST query is '$got'"

cleanup
exit 0
