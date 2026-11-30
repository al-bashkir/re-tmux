#!/bin/sh

# With pane-border-status bottom and a window smaller than the client, the
# status line is drawn on the last line of the window and no border is drawn
# below it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX set -g window-size manual
$TMUX set -g status off
$TMUX set -g pane-border-status bottom
$TMUX splitw -h cat
$TMUX resize-window -x40 -y10
$TMUX select-pane -T PANEX
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
last=$($TMUX2 capture-pane -p | sed -n 10p)
below=$($TMUX2 capture-pane -p | sed -n 11p)

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
case "$last" in *PANEX*) ;; *) echo "no status on line 10: $last"; exit 1 ;; esac
case "$below" in *─*|*┴*|*┘*)echo "border below the window: $below"; exit 1 ;; esac
exit 0
