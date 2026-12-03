#!/bin/sh

# A regular expression search stops at the last line of the grid when that line
# is marked as wrapped (tmux 50d0348b64 "Stop at the right end line when
# walking wrapped lines"). A scroll region that leaves out the last row makes
# the last row wrapped: the "y" is written at its start after the wrap.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x 80 -y 10 -s s \
	"printf '\\033[1;9r\\033[2J\\033[1;1Hhello world\\033[10;80Hxy'; sleep 100" ||
	exit 1
sleep 1
$TMUX set -g mode-keys vi || exit 1

# The last row has y at the start and x at the end.
got=$($TMUX capture-pane -p | tail -1 | cut -c1,80 | tr -d '\n')
[ "$got" = yx ] || fail "last row: got '$got'"

$TMUX copy-mode || fail "copy-mode failed"
$TMUX send -X search-backward 'wor.d' || fail "search-backward failed"
got=$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')
[ "$got" = 6,0 ] || fail "regex search backward: got '$got', expected '6,0'"
$TMUX send -X search-forward 'x.*' || fail "search-forward failed"
got=$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')
[ "$got" = 79,9 ] || fail "regex search forward: got '$got', expected '79,9'"

$TMUX kill-server 2>/dev/null
exit 0
