#!/bin/sh

# In copy mode at the top of a long history, making the window taller takes
# lines out of the history. The scroll offset must not stay larger than what is
# left (an unsigned underflow: a panic in a debug build).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

# Long lines: a wider window joins the wrapped lines and the history shrinks.
$TMUX -f/dev/null new -d -x40 -y5 "yes aaaaaaaaaabbbbbbbbbbccccccccccddddddddddeeeeeeeeeeffffffffff | head -300; sleep 100" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
$TMUX resize-window -x 200 -y 40 || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || { echo "server or mode gone"; exit 1; }
$TMUX resize-window -x 40 -y 5 || exit 1
sleep 1
[ "$($TMUX display -p alive)" = alive ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
