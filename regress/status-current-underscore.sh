#!/bin/sh

# The current window, pane and session are underlined in the status line by
# default (tmux f59921ce18): window-status-current-style, pane-status-current-style
# and session-status-current-style are "underscore".

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX2 capture-pane -p -e -t0 | cat -v
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX new -d -x70 -y10 -s main -n first cat || exit 1
$TMUX neww -d -n second cat || exit 1
for o in window-status-current-style pane-status-current-style session-status-current-style; do
	[ "$($TMUX show -gwv $o)" = underscore ] || fail "$o: '$($TMUX show -gwv $o)'"
done

$TMUX2 new -d -x70 -y10 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# The last line of the outer screen is the status line of the inner server: the
# current window (first) is underlined, the other (second) is not.
line=$($TMUX2 capture-pane -p -e -t0 | tail -n 1 | cat -v)
echo "$line" | grep -q '\^\[\[4m[^m]*first' || fail "current window not underlined"
echo "$line" | grep -q '\^\[\[4m[^m]*second' && fail "other window underlined"
# The style can still be changed.
$TMUX set -gw window-status-current-style default || exit 1
sleep 1
line=$($TMUX2 capture-pane -p -e -t0 | tail -n 1 | cat -v)
echo "$line" | grep -q '\^\[\[4m' && fail "underline after the style is default"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
