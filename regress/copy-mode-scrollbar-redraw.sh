#!/bin/sh

# Scrolling in copy mode redraws the scrollbar of the pane, also when the
# redraw is deferred because output of the client is still queued (tmux
# 3485e1c089 and 1a6de01210, tidy up server_client_check_redraw): the pane
# flags are cleared at the end of each loop, so the deferred redraw must keep
# a client flag. The scrollbar on the outer screen must be the same as on the
# screen of a client that attaches afterwards.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
DIR=$(mktemp -d) || exit 1
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX3 kill-server 2>/dev/null
	rm -rf "$DIR"
	exit 1
}

$TMUX new -d -x40 -y10 -s main 'seq 1 100; sleep 100' || exit 1
$TMUX set -g status off || fail "set status"
$TMUX set -g pane-scrollbars on || fail "set pane-scrollbars"
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX attach" || fail "new outer"
sleep 1

$TMUX copy-mode || fail "copy-mode"
for k in scroll-up scroll-up page-up cursor-up cursor-up; do
	$TMUX send-keys -X $k || fail "send-keys -X $k"
	sleep 0.3
done
sleep 0.5
$TMUX2 capture-pane -p -e >"$DIR/live" || fail "capture live"

$TMUX3 new -d -x40 -y10 -s b "env TERM=xterm-256color $TMUX attach" || fail "new outer 2"
sleep 1
$TMUX3 capture-pane -p -e >"$DIR/fresh" || fail "capture fresh"
cmp -s "$DIR/live" "$DIR/fresh" || fail "scrollbar differs: $(diff "$DIR/live" "$DIR/fresh" | cat -v | head -n 4)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null
rm -rf "$DIR"
exit 0
