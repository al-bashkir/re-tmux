#!/bin/sh

# resize-pane -T takes lines of the history back to the top of the screen and
# moves the cursor down by that count, so the rows below the cursor are gone.
# The count is the number of rows below the cursor, or the size of the
# history when that is smaller. In a pane in a mode the command does nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# wait_for_title NAME: wait up to 30 seconds until the pane NAME has the title
# DONE. The pane sets it after its other output, so the output is parsed.
wait_for_title() {
	i=0
	while [ $i -lt 300 ]; do
		[ "$($TMUX display -p -t "$1:" '#{pane_title}')" = DONE ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	return 1
}

$TMUX new -d -s keep -x80 -y24 'sleep 100' || exit 1
$TMUX set -g history-limit 1000

# state NAME: the history size, the cursor row, and the history with the
# screen, rows joined with "/".
state() {
	echo "$($TMUX display -p -t "$1:" '#{history_size},#{cursor_y}') $($TMUX capturep -p -S - -E - -t "$1:" | sed 's/^$/./' | paste -sd/ -)"
}

# start NAME LINES ROW: a pane of 10 rows that prints LINES lines and then puts
# the cursor on the row ROW.
start() {
	$TMUX new -d -s "$1" -x10 -y10 "seq 1 $2; printf '\033[$3;1H\033]2;DONE\007'; sleep 100" || fail "$1: new-session"
	wait_for_title "$1" || fail "$1: the pane did not finish"
}

# 30 lines: the history has 21 rows. The cursor is on row 2 (the text 23), so
# 8 rows are below it. They go, 8 rows of the history come back to the screen,
# and the cursor goes to row 9 (the last row, counted from 0).
start many 30 2
out=$(state many)
want='21,1 1/2/3/4/5/6/7/8/9/10/11/12/13/14/15/16/17/18/19/20/21/22/23/24/25/26/27/28/29/30/.'
[ "$out" = "$want" ] || fail "many before: got '$out', want '$want'"
$TMUX resize-pane -T -t many: || fail "many: resize-pane -T"
out=$(state many)
want='13,9 1/2/3/4/5/6/7/8/9/10/11/12/13/14/15/16/17/18/19/20/21/22/23'
[ "$out" = "$want" ] || fail "many after: got '$out', want '$want'"

# 13 lines: the history has 4 rows, fewer than the 8 rows below the cursor.
start few 13 2
out=$(state few)
want='4,1 1/2/3/4/5/6/7/8/9/10/11/12/13/.'
[ "$out" = "$want" ] || fail "few before: got '$out', want '$want'"
$TMUX resize-pane -T -t few: || fail "few: resize-pane -T"
out=$(state few)
want='0,5 1/2/3/4/5/6/7/8/9/10'
[ "$out" = "$want" ] || fail "few after: got '$out', want '$want'"

# No history: nothing changes.
start none 5 2
out=$(state none)
$TMUX resize-pane -T -t none: || fail "none: resize-pane -T"
[ "$(state none)" = "$out" ] || fail "none: changed to '$(state none)' from '$out'"

# The cursor is on the last row: no row is below it, so nothing changes.
start last 30 10
out=$(state last)
$TMUX resize-pane -T -t last: || fail "last: resize-pane -T"
[ "$(state last)" = "$out" ] || fail "last: changed to '$(state last)' from '$out'"

# In copy mode the command does nothing.
start mode 30 2
out=$(state mode)
$TMUX copy-mode -t mode:
$TMUX resize-pane -T -t mode: || fail "mode: resize-pane -T"
$TMUX send-keys -t mode: -X cancel
[ "$(state mode)" = "$out" ] || fail "mode: changed to '$(state mode)' from '$out'"

$TMUX kill-server 2>/dev/null
exit 0
