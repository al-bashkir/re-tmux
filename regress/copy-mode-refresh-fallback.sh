#!/bin/sh

# refresh-now copies only what changed when it can. When the pane was made
# wider, its lines were joined again: the numbers of the lines do not match the
# copy, so it copies the whole pane again and keeps the view on the same lines.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

FIFO=$(mktemp -u)
mkfifo $FIFO || exit 1
trap "rm -f $FIFO" 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX -f/dev/null new -d -x20 -y10 "seq 1 30; while read l; do echo \$l; done <$FIFO" || exit 1
exec 3>$FIFO
sleep 1

$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
$TMUX send-keys -X page-down || exit 1
got=$($TMUX display -p 'o=#{scroll_position} l=#{copy_position_limit}')
[ "$got" = "o=13 l=21" ] || fail "before: $got"

$TMUX resize-window -x 40 || exit 1
echo after >&3
sleep 0.5
got=$($TMUX display -p 'o=#{scroll_position} l=#{copy_position_limit}')
[ "$got" = "o=13 l=21" ] || fail "resized: $got"

# One more line is in the history, and the view still shows the same lines.
$TMUX send-keys -X refresh-now || fail "refresh-now"
got=$($TMUX display -p 'o=#{scroll_position} l=#{copy_position_limit} y=#{copy_cursor_y}')
[ "$got" = "o=14 l=22 y=0" ] || fail "refreshed: $got"
got=$($TMUX capture-pane -M -p | head -3 | tr '\n' ' ')
[ "$got" = "23 24 25 " ] || fail "screen: $got"

$TMUX kill-server 2>/dev/null
exit 0
