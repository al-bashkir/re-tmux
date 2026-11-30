#!/bin/sh

# tmux 3.7 binds MouseDown1Border to "select-pane -M" in the root table, so a
# click on a pane border clears the marked pane (floating panes are selected
# by it). tmux 3.8 binds it to "select-pane -t =" and keeps the mark, so this
# script does not pass on 3.8.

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
$TMUX split-window -h cat || exit 1
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX list-keys -T root | grep -q 'MouseDown1Border .*select-pane -M' ||
	fail "no MouseDown1Border binding"

# A click on a pane keeps the mark; a click on the border (column 41) clears it.
$TMUX select-pane -m -t:.0 || exit 1
[ "$($TMUX display -p -t:.0 '#{pane_marked}')" = 1 ] || fail "pane not marked"
click 10 5
[ "$($TMUX display -p -t:.0 '#{pane_marked}')" = 1 ] || fail "click on a pane cleared the mark"
click 41 5
[ "$($TMUX display -p -t:.0 '#{pane_marked}')" = 0 ] || fail "click on the border kept the mark"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
