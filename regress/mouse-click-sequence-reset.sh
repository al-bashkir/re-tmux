#!/bin/sh

# A double click needs both clicks on the same pane: when the second click is
# on another pane (or another type of place), it starts a new sequence and is
# a plain down event.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send mouse events, as SGR sequences, to the client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf "$1")"; }

$TMUX new -d -x81 -y21 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX bind -n SecondClick1Pane set -g @second yes || exit 1
$TMUX bind -n DoubleClick1Pane set -g @double yes || exit 1
$TMUX split-window -h cat || exit 1
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Two clicks, the first on the left pane and the second on the right pane.
mouse '\033[<0;10;5M\033[<0;10;5m\033[<0;60;5M\033[<0;60;5m'
sleep 1
[ -z "$($TMUX show -gqv @second)" ] || fail "second click on another pane"
[ -z "$($TMUX show -gqv @double)" ] || fail "double click on another pane"

# Two clicks on the same pane are a double click.
mouse '\033[<0;60;5M\033[<0;60;5m\033[<0;60;5M\033[<0;60;5m'
sleep 1
[ -n "$($TMUX show -gqv @double)" ] || fail "no double click on the same pane"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
