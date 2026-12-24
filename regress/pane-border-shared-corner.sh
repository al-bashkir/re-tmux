#!/bin/sh
# Fails on tmux 3.8 on purpose: the cell where four panes meet belongs to the active pane.

# In a tiled window of four panes, the cell where their borders cross has the
# colour of the active border whichever pane is active.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

. ./regress-common.inc

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX2 new -d -x41 -y11 'sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX2 set -g pane-border-style fg=red || exit 1
$TMUX2 set -g pane-active-border-style fg=green || exit 1
$TMUX2 set -g pane-border-indicators off || exit 1
for i in 1 2 3; do
	$TMUX2 splitw 'sleep 100' || exit 1
	$TMUX2 select-layout tiled || exit 1
done
$TMUX new -d -x41 -y11 "env TERM=screen $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
wait_for_clients 1 $TMUX2 || fail "no client"

# The column and row of the cross.
x=$($TMUX2 display -p -t:0.0 '#{pane_width}')
y=$($TMUX2 display -p -t:0.0 '#{pane_height}')

# cross: the colour sequence that is in effect at the cross.
cross() {
	$TMUX capturep -peN | sed -n "$((y + 1))p" |
		awk -v want=$((x + 1)) '{
			col = 0; colour = "none"
			while (length($0) > 0) {
				if (match($0, /^\033\[[0-9;]*m/)) {
					s = substr($0, 3, RLENGTH - 3)
					if (s == "31" || s == "32" || s == "39") colour = s
					$0 = substr($0, RLENGTH + 1)
					continue
				}
				if (match($0, /^\033[()].|^[\016\017]/)) {
					$0 = substr($0, RLENGTH + 1)
					continue
				}
				if (++col == want) { print colour; exit }
				$0 = substr($0, 2)
			}
		}'
}

for p in 0 1 2 3; do
	$TMUX2 select-pane -t:0.$p || exit 1
	sleep 0.3
	[ "$(cross)" = 32 ] || fail "pane $p: the cross has colour $(cross)"
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
