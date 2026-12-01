#!/bin/sh

# Entering the alternate screen discards the resizes that wait for the timer,
# so the program in the pane never sees the intermediate size (the flicker of
# programs that enter the alternate screen on every SIGWINCH). This is the
# behaviour of tmux fe986a52d6. /usr/bin/tmux 3.8 fails it on purpose:
# 161dbaf1ce sends the current size at once, so the program sees 24 70.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
trap 'rm -f $TMP; $TMUX kill-server 2>/dev/null' 0 1 15

$TMUX new -d -x80 -y24 "sh -c 'read a; printf \"\\033[?1049h\"; sleep 2; stty size >$TMP; sleep 10'" || exit 1
$TMUX set -g window-size manual || exit 1
sleep 0.5

# The first resize is sent at once and starts the timer; the second waits.
$TMUX resize-window -x60 || exit 1
sleep 0.05
$TMUX resize-window -x70 || exit 1
# The program enters the alternate screen while the second resize waits.
$TMUX send-keys Enter
sleep 3

[ "$($TMUX display-message -p '#{pane_width}')" = 70 ] || { echo "pane is not 70 wide"; exit 1; }
size=$(cat $TMP)
[ "$size" = "24 60" ] || { echo "program size is '$size', want '24 60'"; exit 1; }
exit 0
