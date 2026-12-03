#!/bin/sh

# The scrollbar options are cached in the window (tmux e06207c914): a window
# made after pane-scrollbars was set, a window option set with -w and an option
# that is unset all give the right pane width (a scrollbar of width 1 takes a
# column from the pane when the option is on).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# width $window $wanted $what
width() {
	got=$($TMUX display -p -t "$1" '#{pane_width}')
	[ "$got" = "$2" ] || fail "$3: width $got (wanted $2)"
}

$TMUX new -d -x40 -y10 -s s1 'sleep 100' || exit 1
width :0 40 "no scrollbar"

$TMUX set -g pane-scrollbars on || exit 1
$TMUX new-window -d 'sleep 100' || exit 1
width :1 39 "window made after set -g"
width :0 39 "window made before set -g"

$TMUX set -w -t :1 pane-scrollbars off || exit 1
width :1 40 "set -w off"
width :0 39 "other window"

$TMUX set -wu -t :1 pane-scrollbars || exit 1
width :1 39 "set -wu"

$TMUX set -g pane-scrollbars off || exit 1
width :0 40 "set -g off"
width :1 40 "set -g off, second window"
$TMUX new-window -d 'sleep 100' || exit 1
width :2 40 "window made after set -g off"

$TMUX kill-server 2>/dev/null
exit 0
