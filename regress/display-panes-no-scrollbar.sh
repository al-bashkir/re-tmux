#!/bin/sh

# display-panes zooms the window and hides the scrollbars while it is open:
# the zoomed pane has the width of the window, and the unzoomed width still
# counts the scrollbar of the pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
TMUX_TMPDIR="$TMP"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -rf "$TMP"
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_format()
{
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX display-message -p -t "$1" "$2" 2>/dev/null)
		[ "$got" = "$3" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "$1: expected '$3' for $2, got '$got'"
}

$TMUX new-session -d -s m -x 80 -y 24 'cat' || fail "new-session failed"
$TMUX split-window -h -t m:0 'cat' || fail "split-window failed"
$TMUX set -w -t m:0 pane-scrollbars on || fail "set pane-scrollbars failed"
$TMUX set -w -t m:0 pane-scrollbars-style "width=2,pad=1" ||
	fail "set pane-scrollbars-style failed"

wait_format m:0.0 '#{pane_width}x#{pane_height}' 37x24

$TMUX display-panes -d 0 -t m:0.0 || fail "display-panes failed"
wait_format m:0.0 '#{pane_mode}' panes-mode
wait_format m:0.0 '#{window_zoomed_flag}' 1
wait_format m:0.0 '#{pane_width}x#{pane_height}' 80x24
wait_format m:0.0 '#{pane_unzoomed_width}x#{pane_unzoomed_height}' 37x24

exit 0
