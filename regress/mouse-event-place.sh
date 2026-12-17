#!/bin/sh

# The place of a mouse click in a pane: the formats that use the pane of the
# event (mouse_word, mouse_x, mouse_y) have a value for a click in a pane, and
# none for a click on the border or the status line. The status line at the
# top moves the lines.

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

$TMUX new -d -x81 -y21 "printf 'hello world\n'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX split-window -h "printf 'one two\nthree four\n'; cat" || exit 1
$TMUX bind -n MouseDown1Pane \
	set -gF @r '#{pane_index}:#{mouse_x}:#{mouse_y}:#{mouse_word}' || fail "bind failed"
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
until [ -n "$($TMUX list-clients 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the client did not attach"
	sleep 0.1
done
# The client has turned the mouse on in the outer pane.
n=0
until [ "$($TMUX2 display-message -p '#{mouse_any_flag}')" = 1 ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the client did not turn the mouse on"
	sleep 0.1
done

# Left pane (columns 1 to 40), first line; the word under the click.
click 2 1
want "0:1:0:hello" "left pane"
# Right pane (columns 42 to 81), second line.
click 44 2
want "1:2:1:three" "right pane"
# The border (column 41): no word.
$TMUX bind -n MouseDown1Border \
	set -gF @r 'border:#{mouse_x}:#{mouse_word}' || fail "bind border failed"
click 41 1
want "border::" "border"

# The status line at the top moves the lines by one.
$TMUX set -g status on || exit 1
$TMUX set -g status-position top || exit 1
# The client has drawn the status line on the first line.
n=0
until [ "$($TMUX2 capture-pane -p | head -n 1 | cut -c 1-3)" = "[0]" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the status line did not move to the top"
	sleep 0.1
done
click 2 2
want "0:1:0:hello" "status top, left pane"
click 44 3
want "1:2:1:three" "status top, right pane"
# A click on the left of the status line is in no pane: it has no word.
$TMUX bind -n MouseDown1StatusLeft \
	set -gF @r 'status:#{mouse_x}:#{mouse_word}' || fail "bind status failed"
click 2 1
want "status:1:" "status line"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
