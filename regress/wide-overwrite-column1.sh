#!/bin/sh

# Writing at column 1 over the second half of a wide character at column 0
# removes the wide character, as it does at other columns.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# Line 1: U+4F60 at column 0, then X over its second half (column 1).
# Line 2: the same at column 2 (Y at column 3), for comparison.
LC_ALL=C.UTF-8 $TMUX new -d -x20 -y5 \
	"printf '\\344\\275\\240\\033[1;2HX\\033[2;3H\\344\\275\\240\\033[2;4HY'; cat" || exit 1
sleep 0.5
got=$($TMUX capturep -p | head -2)
want=$(printf ' X\n   Y')
[ "$got" = "$want" ] || fail "got '$got', wanted '$want'"

$TMUX kill-server 2>/dev/null
exit 0
