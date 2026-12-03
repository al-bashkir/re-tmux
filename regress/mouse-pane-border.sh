#!/bin/sh

# A mouse click on the border between two panes is a click on the border, for
# a vertical border (side by side panes) and for a horizontal one (stacked).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send a click, as SGR sequences, to the client that runs in the outer server.
click() { $TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"; sleep 1; }

$TMUX new -d -x81 -y21 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX bind -n MouseDown1Pane set -g @hit pane || exit 1
$TMUX bind -n MouseDown1Border set -g @hit border || exit 1
$TMUX split-window -h cat || exit 1
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Two panes side by side: the border is column 41 (1-based).
click 41 5
[ "$($TMUX show -gv @hit)" = "border" ] || fail "vertical border: $($TMUX show -gv @hit)"
click 10 5
[ "$($TMUX show -gv @hit)" = "pane" ] || fail "pane: $($TMUX show -gv @hit)"

# Two panes stacked: the border is row 11 (1-based).
$TMUX kill-pane || exit 1
$TMUX split-window -v cat || exit 1
$TMUX set -g @hit none
click 10 11
[ "$($TMUX show -gv @hit)" = "border" ] || fail "horizontal border: $($TMUX show -gv @hit)"
click 10 5
[ "$($TMUX show -gv @hit)" = "pane" ] || fail "pane: $($TMUX show -gv @hit)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
