#!/bin/sh

# tmux bcc73e0db4 "Change NOTHING (which means only redraw the indicator) to
# MOVE. And redefine NOTHING as actually nothing": scroll-down at the bottom of
# the history and scroll-up at the top change nothing, so the cursor stays where
# it is (scroll-down moved the cursor up one line before).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
pos() { $TMUX display -p 'oy=#{scroll_position} cy=#{copy_cursor_y} cx=#{copy_cursor_x}'; }

$TMUX new -d -x40 -y10 "seq 1 100; sleep 100" || exit 1
$TMUX set -g mode-keys vi || exit 1
sleep 1

$TMUX copy-mode || exit 1
$TMUX send -X cursor-up || exit 1
$TMUX send -X cursor-up || exit 1
before=$(pos)
$TMUX send -X scroll-down || exit 1
$TMUX send -X scroll-down || exit 1
[ "$(pos)" = "$before" ] || fail "scroll-down at the bottom: '$before' then '$(pos)'"

# Go to the top of the history; scroll-up there changes nothing either.
$TMUX send -N 100 -X scroll-up || exit 1
before=$(pos)
$TMUX send -X scroll-up || exit 1
[ "$(pos)" = "$before" ] || fail "scroll-up at the top: '$before' then '$(pos)'"

# Moving the cursor and scrolling elsewhere still work.
$TMUX send -X cursor-down || exit 1
[ "$(pos)" != "$before" ] || fail "cursor-down did not move"
$TMUX send -X scroll-down || exit 1
[ "$(pos)" != "$before" ] || fail "scroll-down away from the bottom did not scroll"

$TMUX kill-server 2>/dev/null
exit 0
