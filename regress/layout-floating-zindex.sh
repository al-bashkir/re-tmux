#!/bin/sh

# The window keeps a Z index list of its panes next to the pane list. Finding
# a pane by position ({top}, {bottom-right}, ...) walks the Z index list, so
# split-window, kill-pane, break-pane, join-pane and select-layout must keep
# it in step with the pane list.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# at POS WANT: the pane at the position POS has the id WANT.
at() {
	got=$($TMUX display -p -t"{$1}" '#{pane_id}') || fail "no pane at $1"
	[ "$got" = "$2" ] || fail "pane at $1 is $got, not $2"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d -v 'sleep 100' || exit 1
$TMUX split-window -d -h 'sleep 100' || exit 1
at top-left %0
at top-right %2
at bottom-right %1

# Kill a pane: the pane next to it is found there.
$TMUX kill-pane -t%1 || fail "kill-pane"
at top-left %0
at top-right %2

# Break a pane to another window and join it back before the first.
$TMUX break-pane -d -s%2 || fail "break-pane"
at bottom-right %0
$TMUX join-pane -d -b -h -s%2 -t%0 || fail "join-pane -b"
at top-left %2
at top-right %0
$TMUX join-pane -d -v -s%0 -t%2 || fail "join-pane"
at top-left %2
at bottom-left %0

# A layout rebuilds the list.
$TMUX select-layout even-horizontal || fail "select-layout"
at top-left %2
at top-right %0

$TMUX kill-server 2>/dev/null
exit 0
