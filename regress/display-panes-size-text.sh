#!/bin/sh

# display-panes shows the size of a big pane at the right end of its first
# line: for a pane of 80 columns "80x24" fills the last five columns.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX display-panes -b -d 0 || fail "display-panes"
sleep 1

line=$($TMUX2 capture-pane -p -t a | sed -n 1p)
want="$(printf '%75s80x24' '')"
[ "$line" = "$want" ] || fail "row 1 is '$line', not '$want'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
