#!/bin/sh

# A file that cannot be read by the server (here a directory, read for a
# client that is attached) gives the reason from errno.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX new -d -x60 -y10 || exit 1
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX set -g display-time 5000 || exit 1
$TMUX bind -n F5 load-buffer /tmp || exit 1
# F5, from the terminal of the attached client.
$TMUX2 send-keys -H 1b 5b 31 35 7e || exit 1
sleep 0.5
line=$($TMUX2 capture-pane -p | tail -1)

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
case "$line" in
"Is a directory: /tmp"*) exit 0 ;;
*) echo "$line"; exit 1 ;;
esac
