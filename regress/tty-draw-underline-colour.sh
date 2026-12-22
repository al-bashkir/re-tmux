#!/bin/sh

# Fails on tmux 3.8 on purpose: it draws a line with the first underscore colour.
#
# Two cells that differ only in the underscore colour keep their own colours
# when the line is drawn again.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
}
trap cleanup 0 1 15

$INNER new-session -d -s inner -x20 -y3 \
	"printf '\\033[4;58;5;1mA\\033[58;5;2mB'; exec sleep 100" || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -s terminal-features 'xterm*:usstyle' || exit 1

$OUTER new-session -d -s outer -x20 -y3 \
	"env TERM=xterm-256color $INNER -u attach-session -t inner" || exit 1
$OUTER set-option -g status off || exit 1
sleep 1

# The full redraw draws the line from the grid.
$INNER refresh-client -t "$($INNER list-clients -F '#{client_name}')" || exit 1
sleep 1

got=$($OUTER capture-pane -p -e -t outer | sed -n 1p)
case "$got" in
*"58:5:1"*A*"58:5:2"*B*|*"58;5;1"*A*"58;5;2"*B*) exit 0 ;;
esac
printf '%s\n' "$got" | od -c >&2
exit 1
