#!/bin/sh

# Regional indicators combine in pairs: two flags (four characters) are two
# cells of width 2, not one cell with four characters.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# CA (U+1F1E8 U+1F1E6), US (U+1F1FA U+1F1F8), then x.
$TMUX new -d -x20 -y5 "printf '\360\237\207\250\360\237\207\246\360\237\207\272\360\237\207\270x'; sleep 100" || exit 1
sleep 1
x=$($TMUX display -p '#{cursor_x}')
[ "$x" = 5 ] || fail "two flags and x: cursor at $x, not 5"

# Three indicators: a flag (width 2), then a lone indicator (width 1) that does
# not combine with the pair.
$TMUX respawn-pane -k "printf '\360\237\207\250\360\237\207\246\360\237\207\272x'; sleep 100" || exit 1
sleep 1
x=$($TMUX display -p '#{cursor_x}')
[ "$x" = 4 ] || fail "a flag, an indicator and x: cursor at $x, not 4"

$TMUX kill-server 2>/dev/null
exit 0
