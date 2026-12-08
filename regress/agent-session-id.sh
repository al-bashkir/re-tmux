#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agents.
#
# set-agent-state -i records the session ID of the agent of a pane, and the format
# pane_agent_session gives it. A new ID replaces the old one, an ID that is not valid is an error
# and changes nothing, a pane that has no agent gets none, and the ID goes when the agent ends.
# Needs /proc (Linux): the agent is a script named claude, run by its path (a shell can change PATH).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
# The fake agent: with an argument it prints a line every 0.1 s (the name of a pane is read at an
# output, at most once a second), and it runs until the file stop exists.
cat >"$D/claude" <<'EOF2'
#!/bin/sh
while [ ! -e "${0%/*}/stop" ]; do
	[ $# -eq 0 ] || echo ready
	sleep 0.1
done
EOF2
chmod 755 "$D/claude" || exit 1

cleanup() {
	stop_server $TMUX
	rm -f "$D/claude" "$D/stop"
	rmdir "$D"
}
fail() { echo "$1"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

state() { $TMUX display -p -t"$1" '#{pane_agent_state}'; }
session() { $TMUX display -p -t"$1" '#{pane_agent_session}'; }

stop_server $TMUX

$TMUX new -d -x80 -y24 -s main || { cleanup; exit 1; }
$TMUX neww -d || fail "neww failed"
$TMUX neww -d || fail "neww failed"
$TMUX neww -d || fail "neww failed"
# %1: a known agent (it prints lines), %2: an agent that has printed nothing, %3: a shell.
$TMUX send-keys -t%1 "$D/claude say" Enter
$TMUX send-keys -t%2 "$D/claude" Enter
wait_until "pane %1 has state '$(state %1)', not 'idle'" '[ "$(state %1)" = idle ]'

# No ID yet.
[ -z "$(session %1)" ] || fail "pane %1 has session '$(session %1)' before -i"

# An ID is recorded, and a new one replaces it.
$TMUX set-agent-state -t%1 -i abc || fail "set-agent-state -i abc failed"
[ "$(session %1)" = abc ] || fail "pane %1 has session '$(session %1)', not 'abc'"
$TMUX set-agent-state -t%1 -i /home/u/.pi/agent/sessions/x.jsonl || fail "-i with a path failed"
$TMUX set-agent-state -t%1 -i 0b1c-2d || fail "-i 0b1c-2d failed"
[ "$(session %1)" = 0b1c-2d ] || fail "pane %1 has session '$(session %1)', not '0b1c-2d'"
[ "$(state %1)" = idle ] || fail "-i changed the state of %1 to '$(state %1)'"

# An ID with a state word is allowed.
$TMUX set-agent-state -t%1 -i abc blocked || fail "-i with a state failed"
[ "$(session %1)" = abc ] || fail "pane %1 has session '$(session %1)', not 'abc'"
[ "$(state %1)" = blocked ] || fail "pane %1 has state '$(state %1)', not 'blocked'"

# An ID that is not valid is an error, and nothing changes.
for bad in 'a b' 'a;b' '$(x)' "a'b"; do
	out=$($TMUX set-agent-state -t%1 -i "$bad" 2>&1) && fail "-i '$bad' did not fail"
	[ "$out" = "invalid session id: $bad" ] || fail "-i '$bad' said '$out'"
	[ "$(session %1)" = abc ] || fail "-i '$bad' changed the session to '$(session %1)'"
done
$TMUX set-agent-state -t%1 -i abc nonsense 2>/dev/null && fail "an invalid state did not fail"
[ "$(session %1)" = abc ] || fail "an invalid state changed the session"

# No state word and no -i is an error as before.
$TMUX set-agent-state -t%1 2>/dev/null && fail "set-agent-state with nothing to set did not fail"

# A pane that is not an agent: no ID.
out=$($TMUX set-agent-state -t%3 -i abc 2>&1) && fail "-i in a shell did not fail"
[ "$out" = "no agent in pane" ] || fail "-i in a shell said '$out'"
[ -z "$(state %3)" ] || fail "-i in a shell made an agent"
[ -z "$(session %3)" ] || fail "-i in a shell stored a session"

# A pane whose foreground job is an agent that has not shown yet becomes an agent.
wait_until "-i in pane %2 did not work" '$TMUX set-agent-state -t%2 -i def 2>/dev/null'
[ "$(session %2)" = def ] || fail "pane %2 has session '$(session %2)', not 'def'"
[ "$(state %2)" = idle ] || fail "pane %2 has state '$(state %2)', not 'idle'"

# The agents end: the ID goes with them.
: >"$D/stop"
wait_until "pane %1 has session '$(session %1)' after its agent ended" '[ -z "$(session %1)" ]'
wait_until "pane %2 has session '$(session %2)' after its agent ended" '[ -z "$(session %2)" ]'
# A guessed agent goes with its program, a reported one stays (the state is only for the command).
wait_until "pane %2 has state '$(state %2)' after its agent ended" '[ -z "$(state %2)" ]'

cleanup
exit 0
