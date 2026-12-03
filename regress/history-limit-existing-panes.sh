#!/bin/sh

# When history-limit is lowered, the history of the panes that exist already is
# cut to the new limit, not only the history of new panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
trap "$TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX new -d -x40 -y10 'seq 1 200; sleep 100' || exit 1
sleep 1
size=$($TMUX display -p '#{history_size}')
[ "$size" -ge 150 ] || fail "history before: $size"

$TMUX set -g history-limit 20 || exit 1
size=$($TMUX display -p '#{history_size}')
[ "$size" -le 20 ] || fail "history after: $size"

# A history that is under the limit is not changed.
$TMUX set -g history-limit 1000 || exit 1
size=$($TMUX display -p '#{history_size}')
[ "$size" -ge 1 ] && [ "$size" -le 20 ] || fail "history after raising the limit: $size"
exit 0
