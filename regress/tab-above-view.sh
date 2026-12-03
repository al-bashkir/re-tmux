#!/bin/sh

# A client that is smaller than its window sees only a part of it. A pane
# above that part that prints a tab (a cell that is written on its own) must
# not stop the server: the cell is not visible, so nothing is drawn.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

GO=$(mktemp -u)
trap "rm -f $GO" 0 1 15
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -s main -x80 -y60 \
	"while [ ! -f $GO ]; do sleep 0.1; done; printf 'a\tb\tc'; sleep 100" || exit 1
$TMUX set -g status off
$TMUX set -g window-size manual
$TMUX split-window -v -t main 'sleep 100' || exit 1
$TMUX2 new -d -s outer -x80 -y24 "env TERM=xterm-256color $TMUX attach -t main" || exit 1
sleep 1
[ "$($TMUX display -p -t main '#{window_height}')" = 60 ] || fail "window is not 60 rows"
touch $GO
sleep 1
$TMUX has -t main 2>/dev/null || fail "server stopped"
$TMUX capture-pane -p -t main:0.0 | head -n 1 | grep -q '^a[[:space:]]*b[[:space:]]*c$' || fail "tabs not written"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
