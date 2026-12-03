#!/bin/sh

# The resize keys change the right and bottom borders of a floating pane: M-Up,
# M-Left, C-Up and C-Left make it smaller (tmux ab92b27226) and M-Down, M-Right,
# C-Down and C-Right make it larger, as for a tiled pane (where Up and Left
# make it larger). The condition of the bindings is `#{?floating_pane_flag}`
# (the text, which is always true: a tmux 3.8 quirk kept as it is), so this
# script tests a floating pane only.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -x 30 -y 10 -X 20 -Y 6 'sleep 100' || fail "new-pane"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_id}')" = %1 ] || fail "the floating pane is not active"

size() { $TMUX list-panes -F '#{pane_id} #{pane_width} #{pane_height}' | grep '^%1 ' | cut -d' ' -f2,3; }
# chk KEY DW DH: the key changes the size by these amounts.
chk() {
	set -- $1 $2 $3 $(size)
	$TMUX2 send-keys -t a C-b "$1"
	sleep 0.5
	want="$(($4 + $2)) $(($5 + $3))"
	[ "$(size)" = "$want" ] || fail "$1: '$(size)', want '$want'"
}

chk M-Up 0 -5
chk M-Down 0 5
chk M-Left -5 0
chk M-Right 5 0
chk C-Up 0 -1
chk C-Down 0 1
chk C-Left -1 0
chk C-Right 1 0

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
