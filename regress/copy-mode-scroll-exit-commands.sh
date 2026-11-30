#!/bin/sh

# The copy mode commands scroll-exit-on, scroll-exit-off and scroll-exit-toggle
# set whether copy mode exits when it is scrolled down to the bottom.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 "seq 1 50; cat" || exit 1
sleep 1

# in_mode: scroll up, run the commands, scroll down to the bottom, and print
# whether the pane is still in a mode.
in_mode() {
	$TMUX copy-mode || exit 1
	$TMUX send-keys -X page-up || exit 1
	for c in "$@"; do
		$TMUX send-keys -X "$c" || fail "send-keys -X $c"
	done
	# Copy mode may be gone after the first of these.
	$TMUX send-keys -X page-down 2>/dev/null
	$TMUX send-keys -X page-down 2>/dev/null
	$TMUX send-keys -X page-down 2>/dev/null
	sleep 0.2
	$TMUX display -p '#{pane_in_mode}'
	$TMUX send-keys -X cancel 2>/dev/null
}

[ "$(in_mode)" = 1 ] || fail "default: copy mode exited"
[ "$(in_mode scroll-exit-on)" = 0 ] || fail "scroll-exit-on: still in copy mode"
[ "$(in_mode scroll-exit-on scroll-exit-off)" = 1 ] || fail "scroll-exit-off: copy mode exited"
[ "$(in_mode scroll-exit-toggle)" = 0 ] || fail "scroll-exit-toggle: still in copy mode"
[ "$(in_mode scroll-exit-toggle scroll-exit-toggle)" = 1 ] || fail "toggle twice: copy mode exited"

$TMUX kill-server 2>/dev/null
exit 0
