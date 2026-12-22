#!/bin/sh

# Fails on tmux 3.8 on purpose: respawn-window leaves no zoom, mark or modal pane behind

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -Ltest -f/dev/null"

status=0
check()
{
	got=$($TMUX display -p -t a:0 "$2")
	[ "$got" = "$3" ] || { echo "$1: got '$got', want '$3'" >&2; status=1; }
}

new()
{
	stop_server $TMUX
	$TMUX new -d -s a -x 80 -y 24 'sleep 100' || exit 1
	$TMUX split-window -d -t a:0 'sleep 100' || exit 1
}

# A zoomed window is not zoomed after it.
new
$TMUX resize-pane -Z -t a:0.1 || exit 1
$TMUX respawn-window -k -t a:0 'sleep 100' || exit 1
check zoom '#{window_zoomed_flag} #{window_panes} #{pane_width}x#{pane_height}' \
	'0 1 80x24'

# A marked pane that goes is not marked any more.
new
$TMUX select-pane -m -t a:0.1 || exit 1
$TMUX respawn-window -k -t a:0 'sleep 100' || exit 1
check mark '#{pane_marked_set} #{window_marked_flag}' '0 0'

# A modal pane that goes does not leave the window modal.
new
$TMUX new-pane -O -t a:0 'sleep 100' || exit 1
$TMUX respawn-window -k -t a:0 'sleep 100' || exit 1
check modal '#{pane_modal_flag} #{window_flags}' '0 *'
$TMUX new-pane -O -t a:0 'sleep 100' || { echo 'modal: no new one' >&2; status=1; }

stop_server $TMUX
exit $status
