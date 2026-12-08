#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# The user options @agents-width and @agents-colour-STATE change the sidebar at once, without a
# new toggle. The width is at most a third of the terminal (the window area stays usable), and a
# value that is not a number above 0 gives the default of 30 columns. The dot of a state has the
# colour of its option.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
ln -s /bin/cat "$D/claude" || exit 1

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$D/claude"
	rmdir "$D"
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

width() { $TMUX display -p -t:0 '#{window_width}'; }
# wait_width N: the window is N columns wide.
wait_width() { wait_until "the window width is $(width), not $1" '[ "$(width)" = '"$1"' ]'; }

stop_server $TMUX2
stop_server $TMUX

$TMUX new -d -x120 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set -s dark-theme-yellow colour208 || fail "set failed"
$TMUX set -s light-theme-yellow colour208 || fail "set failed"
$TMUX neww -d "$D/claude" || fail "neww failed"
$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)

# The default is 30 columns: the window is 90 wide.
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
wait_width 90

# A change of the option takes effect at once. 50 is more than a third of 120: 40 columns.
$TMUX set -g @agents-width 20 || fail "set failed"
wait_width 100
$TMUX set -g @agents-width 50 || fail "set failed"
wait_width 80
$TMUX set -g @agents-width nonsense || fail "set failed"
wait_width 90
$TMUX set -g @agents-width 20 || fail "set failed"
wait_width 100
$TMUX set -g @agents-width 0 || fail "set failed"
wait_width 90

# The dot of a working agent has the theme colour yellow (here colour208 in both themes), and the
# option changes it.
E=$(printf '\033')
$TMUX set-agent-state -t%1 working || fail "set-agent-state failed"
wait_until "the dot is not the theme yellow" '$TMUX2 capture-pane -ep -t0 | grep -q "${E}\[38;5;208m●"'
$TMUX set -g @agents-colour-working red || fail "set failed"
wait_until "the dot is not red" '$TMUX2 capture-pane -ep -t0 | grep -q "${E}\[31m●"'

cleanup
exit 0
