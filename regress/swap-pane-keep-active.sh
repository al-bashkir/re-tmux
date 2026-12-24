#!/bin/sh
# Fails on tmux 3.8 on purpose: there swap-pane -d in one window can change the active pane.

# swap-pane -d with both panes in one window keeps the active pane; in two
# windows the pane that comes in takes the place of the active one.

PATH=/bin:/usr/bin
TERM=screen
. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
stop_server $TMUX
trap '$TMUX kill-server 2>/dev/null' EXIT

fail()
{
	echo "$*" >&2
	exit 1
}
active() { $TMUX display -p -t "$1" '#{pane_id}'; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1

# %0 is active. It is the source, then the target, then neither.
for args in "-s %0 -t %1" "-s %1 -t %0" "-s %1 -t %2"; do
	$TMUX swap-pane -d $args || fail "swap-pane -d $args"
	[ "$(active :0)" = %0 ] || fail "swap-pane -d $args: active is $(active :0)"
done

# Without -d the source takes the focus of the target.
$TMUX swap-pane -s %1 -t %2 || exit 1
[ "$(active :0)" = %2 ] || fail "without -d: active is $(active :0)"

# Two windows: each active pane is replaced.
$TMUX new-window -d 'sleep 100' || exit 1
$TMUX swap-pane -d -s %2 -t %3 || exit 1
[ "$(active :0)" = %3 ] || fail "two windows, window 0: $(active :0)"
[ "$(active :1)" = %2 ] || fail "two windows, window 1: $(active :1)"

exit 0
