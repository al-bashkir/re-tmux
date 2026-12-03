#!/bin/sh

# A client caches the scene it draws for the window (tmux 95afd7549c). After
# kill-window and new-window in one command list the new window can be at the
# address of the window that was freed, with the same generation number: the
# client must draw the new window, not the panes of the old one (which are
# freed). The scene remembers the id of the window as well as its address (C
# only compares the address). The allocator decides if the address is reused, so
# the script repeats the sequence; the check of the id has a unit test in
# src/screen_redraw.rs.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

i=0
while [ $i -lt 6 ]; do
	# The client shows a window with a pane that prints OLD.
	$TMUX new-window "printf 'OLD$i\\n'; sleep 100" || fail "new-window $i"
	sleep 0.5
	$TMUX2 capture-pane -p -t a | grep -q "OLD$i" || fail "the old window is not drawn ($i)"

	# Both commands run before the client draws again.
	$TMUX kill-window \; new-window "printf 'NEW$i\\n'; sleep 100" || fail "kill-window ($i)"
	sleep 0.5
	$TMUX has-session 2>/dev/null || fail "the server stopped ($i)"
	out=$($TMUX2 capture-pane -p -t a)
	echo "$out" | grep -q "NEW$i" || fail "the new window is not drawn ($i): $out"
	echo "$out" | grep -q "OLD$i" && fail "the old window is drawn ($i): $out"

	$TMUX kill-window || fail "kill-window of the new window ($i)"
	sleep 0.3
	i=$((i + 1))
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
