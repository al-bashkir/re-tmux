#!/bin/sh

# Fails on tmux 3.8 on purpose: its server exits, because a negative size of the new pane passes its check.
#
# split-window -f of a floating pane that is almost as wide as the window: when
# there is no room above or below the pane, the size of the new pane is
# negative. The command gives the error "no space for a new pane" and the panes
# stay as they are.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new-session -d -x60 -y20 || exit 1

panes() {
	$TMUX list-panes -t :1 -F '#{pane_width}x#{pane_height}+#{pane_left}+#{pane_top}/#{pane_floating_flag}' |
	    tr '\n' ' '
}

# chk "new-pane arguments" "split-window flags"
chk() {
	$TMUX new-window -d -t :1 || fail "$1 $2: new-window"
	$TMUX new-pane -t :1 $1 || fail "$1 $2: new-pane"
	before=$(panes)
	err=$($TMUX split-window -t :1.1 $2 2>&1) && fail "$1 $2: split-window worked"
	[ "$err" = "no space for a new pane" ] || fail "$1 $2: got '$err'"
	after=$(panes)
	[ -n "$after" ] && [ "$after" = "$before" ] ||
		fail "$1 $2: expected '$before' got '$after'"
	$TMUX kill-window -t :1
}

chk "-x 57 -y 5" "-fvb"
chk "-x 57 -y 12" "-fvb"
chk "-x 57 -y 17" "-fvb"
chk "-x 57 -y 17" "-fv"

$TMUX kill-server 2>/dev/null
exit 0
