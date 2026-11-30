#!/bin/sh

# A layout string that is wrong (with a good checksum) is refused and does not
# stop the server, also when it has a group of cells in angle brackets (the
# tmux 3.7 floating cells, which are not read).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# layout BODY: the layout string with the checksum of the body.
layout() {
	LC_ALL=C awk -v body="$1" 'BEGIN {
		for (i = 0; i < 256; i++)
			ord[sprintf("%c", i)] = i
		csum = 0
		for (i = 1; i <= length(body); i++) {
			csum = int(csum / 2) + (csum % 2) * 32768
			csum = (csum + ord[substr(body, i, 1)]) % 65536
		}
		printf "%04x,%s", csum, body
	}'
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1

for body in \
	'<20x10,5,3,2>' \
	'80x24,0,0<20x10,5,3,2' \
	'80x24,0,0{<20x10,5,3,2>}' \
	'80x24,0,0,0<20x10,5,3,2><5x5,1,1,3>' \
	'80x24,0,0,0<>' \
	'80x24,0,0{,}' \
	'80x24,0,0{40x24,0,0,0,x' \
	'{40x24,0,0,0}' \
	'[40x24,0,0,0]' \
	'80x24,0,0,0<20x10,5,3,2,<1x1,0,0,3>>' \
	'80x24,0,0{40x24,0,0,0<1x1,0,0,1>,x}' \
	'x'
do
	$TMUX select-layout "$(layout "$body")" 2>/dev/null && fail "accepted '$body'"
	$TMUX has-session 2>/dev/null || fail "the server stopped for '$body'"
done

# The window can still be used.
$TMUX split-window -d 'sleep 100' || fail "split-window"
$TMUX select-layout tiled || fail "select-layout tiled"

$TMUX kill-server 2>/dev/null
exit 0
