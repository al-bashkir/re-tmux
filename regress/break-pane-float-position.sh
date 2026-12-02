#!/bin/sh

# A pane that is tiled with join-pane and floated again with break-pane -W
# comes back to the position it had (tmux 898a91903a: the border is added to a
# position only when -X or -Y gives it, not to the position that was saved).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 1

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
info() {
	$TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}+#{pane_left}+#{pane_top} f#{pane_floating_flag}' |
		grep "^%1 " | cut -d' ' -f2-
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -x 20 -y 6 -X 5 -Y 3 'sleep 100' || fail "new-pane"
[ "$(info)" = "18x4+6+4 f1" ] || fail "new-pane: '$(info)'"

# Three rounds give the same position.
for i in 1 2 3; do
	$TMUX join-pane -s %1 || fail "join-pane $i"
	[ "$(info | sed 's/.* //')" = f0 ] || fail "tile $i: '$(info)'"
	$TMUX break-pane -W -s %1 || fail "break-pane -W $i"
	[ "$(info)" = "18x4+6+4 f1" ] || fail "float $i: '$(info)'"
done

# A position given with -X and -Y is still the position of the border.
$TMUX join-pane -s %1 || fail "join-pane"
$TMUX break-pane -W -s %1 -x 20 -y 6 -X 10 -Y 5 || fail "break-pane -W -X -Y"
[ "$(info)" = "18x4+11+6 f1" ] || fail "explicit: '$(info)'"

$TMUX kill-server 2>/dev/null
exit 0
