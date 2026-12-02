#!/bin/sh

# split-window and new-pane unzoom the window first, for floating panes too
# (tmux 2ec1038ffd "Always unzoom before splitting window, for floating panes
# also"). Without it a split of a zoomed floating pane stops the server, and a
# new floating pane in a zoomed window gets a size from memory that is not set.
# The server runs with freed memory overwritten.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# sane LABEL WINDOW: the server is alive and every pane of the window fits in
# the window.
sane() {
	$TMUX has-session 2>/dev/null || fail "$1: server gone"
	ws=$($TMUX display-message -p -t "$2" '#{window_width} #{window_height}') ||
	    fail "$1: no window"
	set -- "$1" $ws
	$TMUX list-panes -t "$2" -F '#{pane_width} #{pane_height}' 2>/dev/null |
	while read -r pw ph; do
		[ "$pw" -le "$2" ] && [ "$ph" -le "$3" ] ||
		    { echo "$1: pane ${pw}x${ph} in window ${2}x${3}"; exit 1; }
	done || fail "$1: bad pane size"
}

MALLOC_PERTURB_=85 $TMUX new -d -x100 -y30 -s main || exit 1

# Split a zoomed floating pane.
$TMUX new-window -d -t :1 || fail "floating: new-window"
$TMUX new-pane -t :1 -x 20 -y 8 -X 10 -Y 5 || fail "floating: new-pane"
$TMUX resize-pane -Z -t :1.1 || fail "floating: zoom"
$TMUX split-window -t :1.1 || fail "floating: split-window"
sane floating :1
[ "$($TMUX display-message -p -t :1 '#{window_zoomed_flag}')" = 0 ] ||
    fail "floating: window still zoomed"
$TMUX kill-window -t :1

# A new floating pane in a zoomed window.
$TMUX new-window -d -t :2 || fail "new-pane: new-window"
$TMUX split-window -t :2 || fail "new-pane: split-window"
$TMUX resize-pane -Z -t :2.1 || fail "new-pane: zoom"
$TMUX new-pane -t :2.1 -x 20 -y 8 || fail "new-pane: new-pane"
sane new-pane :2
$TMUX kill-window -t :2

# display-panes zooms the window; a new floating pane after it.
$TMUX new-window -d -t :3 || fail "panes: new-window"
$TMUX split-window -t :3 || fail "panes: split-window"
$TMUX display-panes -d 0 -t :3.1 || fail "panes: display-panes"
$TMUX new-pane -t :3.1 -x 20 -y 8 cat || fail "panes: new-pane"
sane panes :3

$TMUX kill-server 2>/dev/null
exit 0
