#!/bin/sh

# Copy mode clears a line before it writes it (tmux e0dd40f812): when a line
# that is shorter takes the place of a longer one (the position indicator on
# the first row, or a wide character that does not fit the width left by the
# line numbers) no text of the old line stays on the screen.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# row n: the text of row n of the outer screen (first row is 1).
row() { $TMUX2 capture-pane -p -t a | sed -n "${1}p"; }

# Lines alternate between 16 x and 15 a with a wide character that is cut at the
# width of the text (20 columns less the 4 of the line numbers).
$TMUX new -d -x20 -y6 'i=0; while [ $i -lt 12 ]; do if [ $((i%2)) = 0 ]; then printf "xxxxxxxxxxxxxxxx\r\n"; else printf "aaaaaaaaaaaaaaa\344\270\226\r\n"; fi; i=$((i+1)); done; cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -w -t0 copy-mode-line-numbers absolute || exit 1
$TMUX2 new -d -x20 -y6 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1
$TMUX copy-mode -t0 || fail "copy-mode failed"
# With the cursor at the start of the line the view does not move sideways.
$TMUX send -t0 -X top-line || fail "top-line failed"
$TMUX send -t0 -X start-of-line || fail "start-of-line failed"
sleep 0.5
$TMUX send -t0 -X scroll-up || fail "scroll-up failed"
sleep 0.5
# The first row has the position indicator; the other rows have only their text.
[ "$(row 2)" = "  8 aaaaaaaaaaaaaaa" ] || fail "row 2: '$(row 2)'"
[ "$(row 3)" = "  9 xxxxxxxxxxxxxxxx" ] || fail "row 3: '$(row 3)'"
$TMUX send -t0 -X scroll-up || fail "scroll-up failed"
sleep 0.5
[ "$(row 2)" = "  7 xxxxxxxxxxxxxxxx" ] || fail "row 2 after the second scroll: '$(row 2)'"
[ "$(row 3)" = "  8 aaaaaaaaaaaaaaa" ] || fail "row 3 after the second scroll: '$(row 3)'"
# The first row ends with the position, and nothing of the longer line before.
row 1 | grep -q '\[6/13\]$' || fail "row 1: '$(row 1)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
