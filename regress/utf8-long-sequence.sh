#!/bin/sh

# A character can have up to 32 bytes: here a letter with twelve combining
# marks (25 bytes) is one cell and keeps all its marks.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

LC_ALL=C.UTF-8 $TMUX new -d -x30 -y5 "printf 'e'; for i in 1 2 3 4 5 6 7 8 9 10 11 12; do printf '\\314\\201'; done; printf 'X'; cat" || exit 1
sleep 1
[ "$($TMUX display -p '#{cursor_x}')" = 2 ] || fail "cursor: $($TMUX display -p '#{cursor_x}')"
# "e", 12 marks of 2 bytes, "X" and the new line.
n=$($TMUX capture-pane -p | head -1 | wc -c)
[ "$n" = 27 ] || fail "bytes on the line: $n"

$TMUX kill-server 2>/dev/null
exit 0
