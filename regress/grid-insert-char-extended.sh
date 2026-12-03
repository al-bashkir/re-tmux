#!/bin/sh

. ./regress-common.inc

# Insert characters (ICH, CSI @) moves cells that have extended data (UTF-8
# characters, 256 colours); the cells it clears must not take the extended
# data of the cells that moved.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# wait_for $text: wait until the pane shows the text on its first line.
wait_for()
{
	i=0
	while [ $i -lt 50 ]; do
		got=$($TMUX capture-pane -p -t:.0 | head -1)
		[ "$got" = "$1" ] && return
		sleep 0.1
		i=$((i + 1))
	done
	fail "expected '$1' but got '$got'"
}

# Two UTF-8 characters, go to the start of the line, insert two cells.
$TMUX new -d -x20 -y5 "printf '\\303\\251\\303\\250\\033[1G\\033[2@'; sleep 100" || exit 1
wait_for "  éè"
stop_server $TMUX

# The same with characters in 256 colours (the colour is in extended data).
$TMUX new -d -x20 -y5 "printf '\\033[38;5;196mab\\033[0m\\033[1G\\033[1@'; sleep 100" || exit 1
wait_for " ab"
case "$($TMUX capture-pane -p -e -t:.0 | head -1)" in
" $(printf '\033[38;5;196mab')"*) ;;
*) fail "colours: '$($TMUX capture-pane -p -e -t:.0 | head -1 | cat -v)'" ;;
esac

$TMUX kill-server 2>/dev/null
exit 0
