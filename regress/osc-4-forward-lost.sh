#!/bin/sh

# A palette request that the terminal never answers is dropped when it is too
# old, when the client goes away and when the pane goes away; the server must
# not fail.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# Two panes ask for entries that nobody has set, after the client attached.
$TMUX new -d -x80 -y24 "sleep 2; printf '\033]4;201;?\033\\\\'; sleep 30" || exit 1
$TMUX split-window -d "sleep 2; printf '\033]4;202;?\033\\\\'; sleep 30" || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 4

# The pane goes away with the request open.
$TMUX kill-pane -t 1 || fail "kill-pane"
$TMUX has || fail "server after kill-pane"

# The client goes away with the other request open.
$TMUX2 kill-server
sleep 1
$TMUX has || fail "server after the client went"

# The request timer runs with nothing left.
sleep 7
$TMUX has || fail "server after the timer"

$TMUX kill-server 2>/dev/null
exit 0
