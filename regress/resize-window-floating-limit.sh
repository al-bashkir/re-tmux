#!/bin/sh

# A window that has a floating pane between two tiled panes can be made smaller
# than the tiled panes can shrink: the layout stops when no cell can change any
# more (tmux 913e503296) and the server goes on.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 1

OUT=$(mktemp) || exit 1
trap "rm -f $OUT" 0 1 15

# A server that loops does not answer: end the client with SIGKILL. The output goes
# to a file, not to a pipe: the server holds the end of a pipe that it has not read.
tmux() { timeout -s KILL 5 $TMUX "$@"; }
fail() { echo "$1"; tmux kill-server >/dev/null 2>&1; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX splitw -h 'sleep 100' || fail "splitw"
$TMUX select-pane -t 0 || fail "select-pane"
$TMUX new-pane -x 60 -y 5 'sleep 100' || fail "new-pane"

tmux resize-window -x 1 -y 24 >/dev/null 2>&1
tmux display -p ok >"$OUT" 2>&1
[ "$(cat "$OUT")" = ok ] || fail "the server does not answer after resize-window -x 1"
tmux list-panes >"$OUT" 2>&1
[ "$(wc -l <"$OUT")" -eq 3 ] || fail "panes: $(cat "$OUT")"

tmux kill-server >/dev/null 2>&1
exit 0
