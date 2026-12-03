#!/bin/sh

# A wide character written to a pane that is one cell wide is ignored; it must
# not stop the server (the width of the character was taken from the width of
# the pane with an unsigned subtraction that wrapped).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d -h -l 1 'printf "\346\227\245\346\227\245ab"; sleep 100' || fail "split-window"
sleep 1
$TMUX list-panes >/dev/null 2>&1 || fail "the server stopped"
[ "$($TMUX list-panes | wc -l)" -eq 2 ] || fail "panes: $($TMUX list-panes)"

$TMUX kill-server 2>/dev/null
exit 0
