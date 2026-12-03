#!/bin/sh

# A redraw of the window alone does not draw an open popup again (tmux
# 824a07290f): the popup is drawn only when it asks for it. The window is wider
# than the client, so that the cursor moving out of the view redraws the window.
# The bytes that the client writes to its terminal are taken from the outer pane
# with pipe-pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
OUT=$(mktemp) || exit 1

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; rm -f "$OUT"; exit 1; }

$TMUX new -d -x200 -y24 sh || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1
# The command waits for the popup to close.
$TMUX display-popup -x 10 -y 14 -w 30 -h 8 -E 'echo POPUPMARK; exec cat' &
sleep 1
$TMUX2 capture-pane -p | grep -q POPUPMARK || fail "no popup"

$TMUX2 pipe-pane -O "cat >$OUT" || fail "pipe-pane"
sleep 0.5
: >"$OUT"
# The cursor goes to column 150, outside the 80 columns of the client.
$TMUX send-keys -t "$($TMUX list-panes -F '#{pane_id}')" "printf '%150s' x" Enter || fail "send-keys"
sleep 1
[ -s "$OUT" ] || fail "no output for the redraw of the window"
grep -q POPUPMARK "$OUT" && fail "the popup was drawn again"
$TMUX2 capture-pane -p | grep -q POPUPMARK || fail "popup gone after the redraw"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
rm -f "$OUT"
exit 0
