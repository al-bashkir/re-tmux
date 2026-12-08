#!/bin/sh

. ./regress-common.inc

# The formats mouse_status_line and mouse_status_range for a click in the
# status line: the line of the click, and the kind of the range under it (left,
# right, window, session, pane, user, or none). The lines count from the top of
# the status, whether it is at the bottom or at the top of the client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Click at column $1, row $2 (from 1), as an SGR sequence, to the client that
# runs in the outer server; then wait for the binding to set @r.
click()
{
	# A click soon after another one in the same place is a double click.
	sleep 0.5
	$TMUX set -gu @r
	$TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"
	i=0
	while [ $i -lt 50 ]; do
		[ -n "$($TMUX show -gqv @r)" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "no click at $1,$2"
}
want() { [ "$($TMUX show -gqv @r)" = "$1" ] || fail "$2: '$($TMUX show -gqv @r)', expected '$1'"; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g status 2 || exit 1
$TMUX set -g 'status-format[0]' \
	'#[range=left]LL#[norange]#[range=right]RR#[norange]#[range=window|0]WW#[norange]#[range=session|$0]SS#[norange]#[range=pane|%0]PP#[norange]#[range=user|abc]UU#[norange]' ||
	fail "status-format[0]"
$TMUX set -g 'status-format[1]' '#[range=user|second]XX#[norange]' || fail "status-format[1]"
for k in Status StatusLeft StatusRight StatusDefault; do
	$TMUX bind -n MouseDown1$k set -gF @r '#{mouse_status_line}:#{mouse_status_range}' ||
		fail "bind $k"
done

$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	[ $n -lt 200 ] || fail "no client"
	sleep 0.05
	n=$((n + 1))
done
# Wait for the first draw of the status lines.
n=0
until $TMUX2 capture-pane -p | grep -q LLRR; do
	[ $n -lt 100 ] || fail "the status line was not drawn"
	sleep 0.1
	n=$((n + 1))
done

# The status is at the bottom: the lines are the rows 9 and 10.
click 1 9
want "0:left" "left range"
click 3 9
want "0:right" "right range"
click 5 9
want "0:window" "window range"
click 9 9
want "0:pane" "pane range"
click 11 9
want "0:abc" "user range"
click 30 9
want "0:" "no range"
click 1 10
want "1:second" "second line, user range"
click 30 10
want "1:" "second line, no range"

# The status is at the top: the lines are the rows 1 and 2.
$TMUX set -g status-position top || fail "status-position"
n=0
until $TMUX2 capture-pane -p | head -n 1 | grep -q LLRR; do
	[ $n -lt 100 ] || fail "the status line did not move to the top"
	sleep 0.1
	n=$((n + 1))
done
click 3 1
want "0:right" "top, right range"
click 11 1
want "0:abc" "top, user range"
click 1 2
want "1:second" "top, second line"
click 30 2
want "1:" "top, second line, no range"

stop_server $TMUX2
stop_server $TMUX
exit 0
