#!/bin/sh

# Fails on tmux 3.8 on purpose: what a pane writes at cells under an open menu draws over the menu.
#
# A pane under an open menu writes text, clears a line and inserts a character at cells that the
# menu covers. The menu stays, and the pane shows around it.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
}
fail() {
	echo "$1" >&2
	$TMUX2 capture-pane -p >&2
	cleanup
	exit 1
}

# wait_screen MESSAGE COMMAND: wait (at most 10 s) until the command succeeds.
wait_screen() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1"
		sleep 0.1
	done
}

cleanup

# The pane waits for the menu, then writes at the cells of the menu (rows 1 to 4 from column 1)
# and after them.
$TMUX new -d -x40 -y10 "$TMUX wait-for go
printf '\033[2;3HYYYY\033[2;30HONE'
printf '\033[3;1H\033[2K\033[3;30HTWO'
printf '\033[2;1H\033[4h>\033[4l'
printf '\033[4;30HEND'
sleep 100" || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -u -f/dev/null -Ltest attach" || exit 1
$TMUX2 set -g status off || exit 1
wait_screen "no client" '[ -n "$($TMUX list-clients -F "#{client_name}")" ]'
c=$($TMUX list-clients -F '#{client_name}')
# display-menu waits until the menu closes, so run it in the background.
$TMUX display-menu -c "$c" -x0 -y0 First a '' Second b '' >/dev/null 2>&1 &
wait_screen "no menu" '$TMUX2 capture-pane -p | grep -q "First  (a)"'
# The menu is the first 14 cells of rows 1 to 4.
menu_cells() { $TMUX2 capture-pane -p | sed -n '1,4p' | sed 's/^\(.\{14\}\).*/\1/'; }
menu=$(menu_cells)
$TMUX wait-for -S go
wait_screen "no output" '$TMUX2 capture-pane -p | grep -q END'

now=$(menu_cells)
[ "$now" = "$menu" ] || fail "the pane drew over the menu"
$TMUX2 capture-pane -p | grep -q TWO || fail "the pane does not show around the menu"

cleanup
wait
exit 0
