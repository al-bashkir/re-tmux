#!/bin/sh

# The pane-border-format text of a pane with pane-border-status gets all of the
# line but the two border cells at the start, also with scrollbars.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g pane-border-status top || exit 1
$TMUX set -g pane-border-format 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijkl' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

for sb in off on; do
	$TMUX set -wg pane-scrollbars $sb || exit 1
	sleep 1
	line=$($TMUX2 capture-pane -p | sed -n 1p)
	case "$line" in
	*ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789ab) ;;
	*) fail "scrollbars $sb: '$line'" ;;
	esac
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
