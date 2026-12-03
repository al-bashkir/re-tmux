#!/bin/sh

# When the window is narrower than the client, the cell at the window edge is a
# real border (tmux 47f210a9d2 "Replace outside as well as empty cells with the
# border"): the column to the right of the window is a vertical line, and the
# cells further right and below the window are the outside fill.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"

TMP=$(mktemp)
trap "rm -f $TMP; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" \
	0 1 15

fail() {
	echo "$*" >&2
	exit 1
}

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX2 new -d -x40 -y14 "sh -c 'printf OUT; exec sleep 100'" || exit 1
$TMUX2 set -g status off || exit 1
$TMUX2 set -g window-size manual || exit 1
$TMUX2 resizew -x28 -y14 || exit 1

$TMUX new -d -x40 -y14 || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX set -g default-terminal "tmux-256color" || exit 1
$TMUX send -l "$TMUX2 attach" || exit 1
$TMUX send Enter || exit 1
sleep 1

$TMUX capturep -p >$TMP || exit 1

# Every row of the window has the border at column 29 and the outside fill
# after it.
for row in 1 2 7 14; do
	got=$(sed -n "${row}p" $TMP | cut -c29-40)
	want=$(printf '%s' '│···········')
	[ "$got" = "$want" ] || fail "row $row: expected '$want', got '$got'"
done

exit 0
