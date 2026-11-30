#!/bin/sh

# select-layout does not read a group of floating cells in angle brackets
# after a tiled cell (the tmux 3.7 layout strings): the layout is refused with
# an error and the window keeps its layout and its panes.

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
$TMUX set -g status off || exit 1
$TMUX split-window -d 'sleep 100' || exit 1

before=$($TMUX display -p '#{window_layout}')
err=$($TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1>')" 2>&1) && fail "floating layout accepted"
case "$err" in
*"invalid layout"*) ;;
*) fail "error is '$err'" ;;
esac
[ "$($TMUX display -p '#{window_layout}')" = "$before" ] || fail "the layout changed"
[ "$($TMUX display -p '#{window_panes}')" = 2 ] || fail "panes"
got=$($TMUX list-panes -F '#{pane_floating_flag}' | tr '\n' ' ')
[ "$got" = "0 0 " ] || fail "floating flags are $got"

$TMUX kill-server 2>/dev/null
exit 0
