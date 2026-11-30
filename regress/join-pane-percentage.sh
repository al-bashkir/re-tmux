#!/bin/sh

# join-pane -p gives the size as a percentage of the target pane, as -l with
# a percentage does.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX new-window -d cat || exit 1

$TMUX join-pane -d -v -p 25 -s :1 -t :0 || fail "join-pane -p failed"
by_p=$($TMUX display -p -t :0.1 '#{pane_height}')
[ "$by_p" = 6 ] || fail "join-pane -p 25: height $by_p"

$TMUX break-pane -d -s :0.1 || exit 1
$TMUX join-pane -d -v -l 25% -s :1 -t :0 || fail "join-pane -l 25% failed"
by_l=$($TMUX display -p -t :0.1 '#{pane_height}')
[ "$by_l" = "$by_p" ] || fail "join-pane -l 25%: height $by_l, -p gave $by_p"

$TMUX kill-server 2>/dev/null
exit 0
