#!/bin/sh

# resize-pane on a zoomed pane unzooms the window first, and unzooming
# replaces the layout cell of the pane (tmux c552d1bf "Layout cell can be
# replaced by unzoom, fixes use after free"). The command must use the new
# cell: the old one is freed. The server runs with freed memory overwritten.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# height PANE: the height of the pane.
height() { $TMUX display-message -p -t "$1" '#{pane_height}'; }

MALLOC_PERTURB_=85 $TMUX new -d -x80 -y40 -s main || exit 1
$TMUX set -g pane-border-status off || exit 1
$TMUX splitw -v || exit 1
$TMUX splitw -h -t %0 || exit 1
$TMUX selectp -t %0 || exit 1

for arg in "-D 2" "-U 1" "-R 3" "-L 1" "-y 10" "-x 30"; do
	$TMUX resize-pane -Z -t %0 || fail "$arg: zoom failed"
	[ "$($TMUX display-message -p -t %0 '#{window_zoomed_flag}')" = 1 ] ||
		fail "$arg: window not zoomed"
	$TMUX resize-pane -t %0 $arg || fail "$arg: resize-pane failed"
	[ "$($TMUX display-message -p -t %0 '#{window_zoomed_flag}')" = 0 ] ||
		fail "$arg: window still zoomed"
	$TMUX has-session -t main || fail "$arg: server gone"
done

# The size really changed on the new cell.
[ "$(height %0)" = 10 ] || fail "-y 10: height $(height %0)"
[ "$($TMUX display-message -p -t %0 '#{pane_width}')" = 30 ] ||
	fail "-x 30: width not 30"

$TMUX kill-server 2>/dev/null
exit 0
