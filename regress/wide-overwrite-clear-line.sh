#!/bin/sh

# A character written over the second half of a wide character right after a
# clear to the start of the line must not leave two items for the same cells
# in the output list (the server stopped with "collect list not in order").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# U+3042 at the start of the row; then home, clear to the cursor (column 0),
# one to the right, X.
LC_ALL=C.UTF-8 $TMUX new -d -x20 -y5 "printf '\\033[2J\\033[1;1H\343\201\202'; sleep 1; printf '\\033[H\\033[1K\\033[CX'; cat" || exit 1
sleep 2
$TMUX has-session 2>/dev/null || fail "server gone"
got=$($TMUX capturep -p | head -1)
[ "$got" = " X" ] || fail "got '$got'"

$TMUX kill-server 2>/dev/null
exit 0
