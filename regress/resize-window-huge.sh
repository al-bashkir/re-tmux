#!/bin/sh

# A very large window must not stop the server: window_pane_send_resize makes
# the pixel size of the pane from the pixel size of a cell and the number of
# columns, a 16 bit sum that overflowed (and stopped a debug build) for a window
# of 9999 columns. C truncates it to 16 bits.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g window-size manual || fail "set window-size"
$TMUX resize-window -x 9999 -y 9999 || fail "resize-window"
sleep 1
$TMUX has-session 2>/dev/null || fail "the server stopped after resize-window -x 9999 -y 9999"
[ "$($TMUX display -p '#{window_width}x#{window_height}')" = 9999x9999 ] || fail "the window is not 9999x9999"
$TMUX resize-window -x 80 -y 24 || fail "resize-window back"
sleep 0.5
$TMUX has-session 2>/dev/null || fail "the server stopped after resize-window -x 80 -y 24"

$TMUX kill-server 2>/dev/null
exit 0
