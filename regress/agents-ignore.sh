#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agent states.
#
# @agents-ignore leaves out the runs of an agent for one prompt. A script runs `claude --print`
# inside $(...), as a shell function that writes a commit message does: by default the pane gets no
# agent state, from its output or from a hook report (set-agent-state). The same agent run
# without --print is an agent. An empty option ignores nothing, so the next output makes the pane
# an agent; `set -gu` gives the default back, and the next check drops the agent again. The fake
# claude is a script of this test that reads the terminal. Needs /proc (Linux).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
printf '#!/bin/sh\n/bin/cat >/dev/null\n' >"$D/claude" || exit 1
printf '#!/bin/sh\nmsg=$("${0%%/*}/claude" --print)\n' >"$D/gcm" || exit 1
chmod 755 "$D/claude" "$D/gcm" || exit 1

cleanup() {
	stop_server $TMUX
	rm -f "$D/claude" "$D/gcm"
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
# echoed PANE WORD: the pane shows the word (the echo of the terminal: its output was handled).
echoed() { $TMUX capture-pane -p -t"$1" | grep -q "^$2\$"; }
# type PANE WORD: type the word and wait for its echo.
type_word() {
	$TMUX send-keys -t"$1" "$2" Enter
	wait_until "pane $1 did not show $2" "echoed $1 $2"
}

stop_server $TMUX

$TMUX new -d -x80 -y24 -s main "$D/gcm" || { cleanup; exit 1; }
$TMUX neww -d "$D/claude" || fail "neww failed"

# The interactive run is an agent.
$TMUX send-keys -t%1 hello Enter
wait_until "pane %1 has state '$(state %1)', not 'idle'" '[ "$(state %1)" = idle ]'

# The --print run is not, after two outputs a name check apart.
type_word %0 one
sleep 1.2
type_word %0 two
[ -z "$(state %0)" ] || fail "the --print run has state '$(state %0)'"

# A hook report does not make it an agent pane.
$TMUX set-agent-state -t%0 working
[ -z "$(state %0)" ] || fail "a report gave the --print run state '$(state %0)'"

# An empty option ignores nothing: the next output makes the agent.
$TMUX set -g @agents-ignore '' || fail "set failed"
wait_until "pane %0 has state '$(state %0)', not 'idle'" \
	'$TMUX send-keys -t%0 x Enter; [ "$(state %0)" = idle ]'

# The default again: the agent goes.
$TMUX set -gu @agents-ignore || fail "set -u failed"
wait_until "pane %0 still has state '$(state %0)'" \
	'$TMUX send-keys -t%0 y Enter; [ -z "$(state %0)" ]'
[ "$(state %1)" = idle ] || fail "the interactive run has state '$(state %1)'"

cleanup
exit 0
