#!/bin/sh

# A client that changes its size while a mode or a popup is shown: clock mode
# is drawn again in the middle of the new size (and not at all when the pane
# is too small), choose-client puts its list and its preview at the new size
# (the preview has no room in a small pane), and a popup stays where it is, as
# wide and high as it was, and is clipped by a smaller client.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

$TMUX new-session -d -s a -x 80 -y 24 -n a1 cat || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX2 new-session -d -s o -x 80 -y 24 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
CLIENT=$($TMUX list-clients -F '#{client_name}')
[ -n "$CLIENT" ] || fail "no client"

# resize WIDTH HEIGHT: make the outer window (the terminal of the client) this
# size and wait (at most 5 s) until the window of the inner server has it.
resize()
{
	$TMUX2 resize-window -t o -x "$1" -y "$2" || fail "resize-window failed"
	n=0
	while [ "$($TMUX display-message -p -t a:0 '#{window_width}x#{window_height}')" != "$1x$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the window did not get the size $1x$2"
		sleep 0.1
	done
}

# until_is WHAT WANT COMMAND...: wait (at most 5 s) until the output of the
# command is WANT.
until_is()
{
	name=$1
	want=$2
	shift 2
	n=0
	while [ "$("$@")" != "$want" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$name: got '$("$@")', want '$want'"
		sleep 0.1
	done
}

# Clock mode: the first and the last row with a # (the digits are made of #),
# which are in the middle of the pane; the clock needs 5 rows and has none in
# a pane of 4 rows.
hashrows() { $TMUX2 capture-pane -p -t o | grep -n '#' | cut -d: -f1 | sed -n '1p;$p' | tr '\n' ' '; }
$TMUX clock-mode -t a:0 || fail "clock-mode failed"
until_is "clock 80x24" "10 14 " hashrows
resize 100 30
until_is "clock 100x30" "13 17 " hashrows
resize 60 12
until_is "clock 60x12" "4 8 " hashrows
resize 40 7
until_is "clock 40x7" "1 5 " hashrows
resize 20 4
until_is "clock 20x4" "" hashrows
resize 80 24
until_is "clock 80x24 again" "10 14 " hashrows
want "the mode stays" "$($TMUX display-message -p -t a:0 '#{pane_mode}')" "clock-mode"
$TMUX copy-mode -q -t a:0 || fail "copy-mode -q failed"

# choose-client: the row of the client (the name of the terminal is masked) and
# the top row of the preview, whose row depends on the size; there is no room
# for the preview when there are only 12 rows.
$TMUX choose-client -t a:0 -F 'CL #{client_session}' || fail "choose-client failed"
# listrows: the rows (the row number and the text) that have the client or the
# top of the preview.
listrows()
{
	$TMUX2 capture-pane -p -t o | sed -e 's/ *$//' -e 's,/dev/pts/[0-9]*,PTS,' -e 's/\(.*┌ PTS \)(sort.*/\1/' |
		grep -n 'PTS' | tr '\n' ' '
}
until_is "choose-client 80x24" "1:(0) PTS: CL a 13:┌ PTS  " listrows
resize 100 30
until_is "choose-client 100x30" "1:(0) PTS: CL a 16:┌ PTS  " listrows
resize 60 12
until_is "choose-client 60x12" "1:(0) PTS: CL a " listrows
resize 30 8
until_is "choose-client 30x8" "1:(0) PTS: CL a " listrows
resize 80 24
until_is "choose-client 80x24 again" "1:(0) PTS: CL a 13:┌ PTS  " listrows
$TMUX copy-mode -q -t a:0 || fail "copy-mode -q failed"

# A popup of half the client: the corners of the box (row:columns before the
# corner) at each size. The command waits for the popup to close.
box()
{
	$TMUX2 capture-pane -p -t o | sed 's/ *$//' | grep -n '[┌└]' | sed 's/\(.[^┌└]*\)[┌└].*/\1/' |
		while IFS= read -r l; do
			echo "${l%%:*}:$(printf %s "${l#*:}" | wc -m)"
		done | tr '\n' ' '
}
$TMUX display-popup -c "$CLIENT" -w 50% -h 50% -E cat >/dev/null 2>&1 &
until_is "popup at 80x24" "6:19 17:19 " box
resize 100 30
until_is "popup at 100x30" "6:19 17:19 " box
resize 60 12
until_is "popup at 60x12" "1:19 12:19 " box
$TMUX display-popup -C -c "$CLIENT" || fail "display-popup -C failed"
wait
resize 80 24
$TMUX display-popup -c "$CLIENT" -w 30 -h 8 -x 5 -y 3 -E cat >/dev/null 2>&1 &
until_is "fixed popup at 80x24" "1:5 8:5 " box
resize 100 30
until_is "fixed popup at 100x30" "1:5 8:5 " box
resize 20 6
until_is "fixed popup at 20x6" "1:0 6:0 " box
$TMUX display-popup -C -c "$CLIENT" || fail "display-popup -C failed"
wait

exit 0
