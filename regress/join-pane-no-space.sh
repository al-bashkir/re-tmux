#!/bin/sh

# join-pane with no space for the pane is an error with a reason (the same
# text as split-window), and the panes stay where they are. With -b the pane
# goes before the target.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -s big -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-window -d -t big: 'sleep 100' || exit 1
src=$($TMUX list-panes -t big:1 -F '#{pane_id}')
$TMUX join-pane -d -b -s big:1 -t big:0.0 || fail "join -b"
first=$($TMUX list-panes -t big:0 -F '#{pane_id}' | head -n 1)
[ "$first" = "$src" ] || fail "join-pane -b: first pane is $first, not $src"

$TMUX new -d -s small -x80 -y5 'sleep 100' || fail "new small"
$TMUX new-window -d -t small: 'sleep 100' || fail "new window 1"
$TMUX new-window -d -t small: 'sleep 100' || fail "new window 2"

# A pane of 5 lines has space for one more split, not for a third.
$TMUX join-pane -d -s small:1 -t small:0.0 || fail "first join"
out=$($TMUX join-pane -d -s small:2 -t small:0.0 2>&1) && fail "no error for a join with no space"
case "$out" in
*"no space for a new pane") ;;
*) fail "error is '$out'" ;;
esac
n=$($TMUX list-panes -t small:0 | wc -l)
[ "$n" -eq 2 ] || fail "window 0 has $n panes"
n=$($TMUX list-panes -t small:2 | wc -l)
[ "$n" -eq 1 ] || fail "window 2 has $n panes"

$TMUX kill-server 2>/dev/null
exit 0
