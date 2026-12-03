#!/bin/sh

# A menu on a client that is only a few columns wide does not stop the server.
# The menu is clipped to the window and the text of its items is cut short.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g window-size latest || exit 1
$TMUX2 new -d -x3 -y10 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

timeout 5 $TMUX display-menu -x0 -y0 -T Title "First item" a '' "Second" b ''
[ $? = 0 ] || fail "display-menu failed or stopped the server"
sleep 1
[ "$($TMUX display -p ok)" = ok ] || fail "server stopped"
[ "$($TMUX2 capture-pane -p | sed -n 2p)" = "│ F" ] || fail "menu: $($TMUX2 capture-pane -p | head -4)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
