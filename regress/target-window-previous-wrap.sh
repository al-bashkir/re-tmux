#!/bin/sh

# The window target -N counts back from the current window and wraps from the
# first window to the last one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# chk TARGET EXPECTED: the index of the window a target gives.
chk() {
	got=$($TMUX display-message -p -t "$1" '#{window_index}' 2>&1)
	[ "$got" = "$2" ] || fail "target '$1': got '$got', expected '$2'"
}

$TMUX new -d -s s 'sleep 100' || exit 1
for i in 1 2 3; do
	$TMUX new-window -d -t "s:$i" 'sleep 100' || exit 1
done
$TMUX select-window -t s:0 || exit 1

chk "s:-" 3
chk "s:-1" 3
chk "s:-2" 2
chk "s:-5" 3
chk "s:+" 1
chk "s:+5" 1

$TMUX select-window -t s:2 || exit 1
chk "s:-" 1
chk "s:-3" 3
chk "s:+2" 0

$TMUX kill-server 2>/dev/null
exit 0
