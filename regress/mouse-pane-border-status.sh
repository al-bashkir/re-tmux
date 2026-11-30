#!/bin/sh

# With pane-border-status on, a click on the status line of the lower of two
# stacked panes is a click on the border (the line above that pane), not on
# the pane above it.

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
$TMUX set -g pane-border-status top || exit 1
$TMUX bind -n MouseDown1Pane set -g @hit pane || exit 1
$TMUX bind -n MouseDown1Border set -g @hit border || exit 1
$TMUX split-window -v cat || exit 1
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The status line of the lower pane is the row above its first row. The click
# row is 1-based, so it is the top of the pane.
row=$($TMUX display -p -t:.1 '#{pane_top}')
click 10 "$row"
[ "$($TMUX show -gv @hit)" = "border" ] || fail "status line of lower pane: $($TMUX show -gv @hit)"
click 10 $((row + 2))
[ "$($TMUX show -gv @hit)" = "pane" ] || fail "lower pane: $($TMUX show -gv @hit)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
