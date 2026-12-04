#!/bin/sh

# The text of display-panes-format is expanded as bytes: a byte that is not
# valid UTF-8 keeps its bytes in the format (#{n:#{l:..}} gives its length in bytes),
# as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

bad=$(printf 'a\377b')

$TMUX new -d -x80 -y24 -s main 'sleep 100' || fail "new"
$TMUX set -g status off || fail "set status"
$TMUX set -g display-panes-format "L#{n:#{l:$bad}}L" || fail "set display-panes-format"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || fail "new outer"

# The first line shows "L3L" for the three bytes. Wait for it with a limit.
$TMUX display-panes -d 0 || fail "display-panes"
i=0
line=
while [ $i -lt 50 ]; do
	line=$($TMUX2 capture-pane -p -t a | sed -n 1p)
	[ "$line" = L3L ] && break
	sleep 0.1
	i=$((i + 1))
done
[ "$line" = L3L ] || fail "row 1 is '$line', not 'L3L'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
