#!/bin/sh

# The menu of choose-tree was opened by a client that is gone. Another client
# on the window uses the menu. The server does not stop. The server fills
# freed memory, so a use of the client shows. Fails on tmux 3.8 on purpose: C
# uses the freed client and the server stops (tmux fixed it after 3.8 in
# f42b171f).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; $TMUX3 kill-server 2>/dev/null; exit 1; }

MALLOC_PERTURB_=85 $TMUX new -d -s s -x40 -y20 cat || exit 1
$TMUX new-window -d cat || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y20 "env TERM=xterm-256color $TMUX attach -t s" || exit 1
sleep 1

$TMUX choose-tree -t s:0.0 -w || exit 1
sleep 1
# Right button on the second line of the tree opens the menu. No release: one
# that comes in the same input goes to the menu and closes it.
$TMUX2 send-keys -l "$(printf '\033[<2;5;2M')"
sleep 1
$TMUX2 capture-pane -p | grep -q 'Select' || fail "no menu"

# The client that opened the menu goes away; another client attaches.
$TMUX2 kill-server
sleep 1
$TMUX3 new -d -x40 -y20 "env TERM=xterm-256color $TMUX attach -t s" || exit 1
sleep 1
$TMUX3 send-keys x
sleep 1
[ "$($TMUX display -p ok)" = ok ] || fail "server stopped after the key"
[ "$($TMUX display -p -t s:0.0 '#{pane_mode}')" = tree-mode ] || fail "pane mode: $($TMUX display -p -t s:0.0 '#{pane_mode}')"

$TMUX kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null
exit 0
