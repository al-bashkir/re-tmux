#!/bin/sh

# tmux 3a6c717bb8 "Do not exit at bottom if a selection is in progress":
# copy mode started with -e leaves at the bottom of the history when it scrolls
# there, but not while a selection is in progress.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
inmode() { $TMUX display -p '#{pane_in_mode}'; }

$TMUX new -d -x40 -y10 "seq 1 100; sleep 100" || exit 1
sleep 1

# Without a selection, scrolling to the bottom leaves copy mode.
$TMUX copy-mode -e || exit 1
$TMUX send -X scroll-up || exit 1
$TMUX send -X scroll-down || exit 1
[ "$(inmode)" = 0 ] || fail "scroll-down without a selection did not exit"

# With a selection it does not, for scroll-down, page-down and halfpage-down.
$TMUX copy-mode -e || exit 1
$TMUX send -X page-up || exit 1
$TMUX send -X begin-selection || exit 1
$TMUX send -N 20 -X scroll-down || exit 1
[ "$(inmode)" = 1 ] || fail "scroll-down with a selection exited"
$TMUX send -N 5 -X page-down || exit 1
[ "$(inmode)" = 1 ] || fail "page-down with a selection exited"
$TMUX send -N 5 -X halfpage-down || exit 1
[ "$(inmode)" = 1 ] || fail "halfpage-down with a selection exited"
$TMUX send -X scroll-down || exit 1
[ "$(inmode)" = 1 ] || fail "scroll-down at the bottom with a selection exited"

# When the selection is gone the next scroll to the bottom leaves.
$TMUX send -X clear-selection || exit 1
$TMUX send -X page-down || exit 1
[ "$(inmode)" = 0 ] || fail "page-down without a selection did not exit"

$TMUX kill-server 2>/dev/null
exit 0
