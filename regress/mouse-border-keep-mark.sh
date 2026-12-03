#!/bin/sh

# MouseDown1Border is bound to "select-pane -t =" in the root table (tmux
# ff7d45ad05 "Do not cancel mark when click on border"): a click on a pane
# border selects the pane under the mouse and keeps the marked pane.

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

$TMUX list-keys -T root | grep -q 'MouseDown1Border .*select-pane -t =$' ||
	fail "no MouseDown1Border binding"

# The split-window pane (1) is active; the border is at column 41. Mark the
# active pane and click on the border: the mark stays.
$TMUX select-pane -m -t:.1 || exit 1
[ "$($TMUX display -p -t:.1 '#{pane_marked}')" = 1 ] || fail "pane not marked"
click 10 5
[ "$($TMUX display -p -t:.0 '#{pane_active}')" = 1 ] || fail "click on a pane did not select it"
[ "$($TMUX display -p -t:.1 '#{pane_marked}')" = 1 ] || fail "click on a pane cleared the mark"
click 41 5
[ "$($TMUX display -p -t:.1 '#{pane_marked}')" = 1 ] || fail "click on the border cleared the mark"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
