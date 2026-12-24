#!/bin/sh

# The pane that a menu was opened for is killed while the menu is open. The
# menu stays open and is drawn again, and the server does not stop. The
# server fills freed memory, so a use of the pane shows.
# Fails on tmux 3.8 on purpose: C uses the freed pane and the server stops
# (tmux fixed it after 3.8 in 5bfa83d1).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

MALLOC_PERTURB_=85 $TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -h cat || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

pane=$($TMUX display -p -t :.1 '#{pane_id}')
$TMUX display-menu -t "$pane" -x0 -y0 First a '' Second b '' &
sleep 1
$TMUX2 capture-pane -p | grep -q 'First' || fail "no menu"

$TMUX kill-pane -t "$pane" || fail "kill-pane"
sleep 1
$TMUX refresh-client -S
sleep 1
[ "$($TMUX display -p ok)" = ok ] || fail "server stopped after the pane was killed"
$TMUX2 capture-pane -p | grep -q 'First' || fail "menu not drawn after the pane was killed"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
