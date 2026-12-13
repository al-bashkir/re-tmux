#!/bin/sh

# The target "=" (or "{mouse}") is the object that a mouse click is on. For a pane it is the pane of
# the click, and the active pane if the click is on the status line (the window of the click, here
# the second window). For a window it is the window of the click, and the current window if the
# click is on no window. This is as in tmux 3.8.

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
	# A click soon after another one is a double click, which has its own binding.
	sleep 0.6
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

$TMUX new -d -x81 -y21 -n w0 "printf 'hello world\n'; cat" || exit 1
$TMUX split-window -h "printf 'one two\n'; cat" || exit 1
$TMUX select-pane -t 0 || exit 1
$TMUX new-window -d -n w1 "cat" || exit 1
$TMUX split-window -t w1 -h "cat" || exit 1
$TMUX select-pane -t w1.1 || exit 1
$TMUX set -g mouse on || exit 1
# Each binding sets @r from the window and the pane that the target gives: the window name and
# the pane index (the pane of the target for a pane, and the window of the target for a window).
$TMUX bind -n MouseDown1Pane set -gF @r 'pane:#{pane_index}' || fail "bind pane failed"
$TMUX bind -n MouseDown1Status run-shell -t = \
	"$TEST_TMUX -Ltest set -g @r status:#{window_name}:#{pane_index}" || fail "bind status failed"
$TMUX bind -n MouseDown1StatusLeft run-shell -t = \
	"$TEST_TMUX -Ltest set -g @r left:#{window_name}:#{pane_index}" || fail "bind left failed"
$TMUX bind -n MouseDown3Status select-window -t = || fail "bind select failed"
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
until [ -n "$($TMUX list-clients 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the client did not attach"
	sleep 0.1
done
n=0
until [ "$($TMUX2 display-message -p '#{mouse_any_flag}')" = 1 ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the client did not turn the mouse on"
	sleep 0.1
done
# The status line has drawn both windows.
n=0
until [ "$($TMUX2 capture-pane -p | tail -n 1 | cut -c 1-14)" = "[0] 0:w0* 1:w1" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the status line is '$($TMUX2 capture-pane -p | tail -n 1)'"
	sleep 0.1
done

# A click in the right pane of the current window.
click 60 2
want "pane:1" "pane"
# A click on the name of the second window: its window, and its active pane (the one at 1).
click 12 21
want "status:w1:1" "second window"
# A click on the name of the first window: its window, and its active pane (the one at 0).
click 6 21
want "status:w0:0" "first window"
# A click on the session name: the current window and its active pane.
click 2 21
want "left:w0:0" "session name"

# A window target of a click on the status line selects the window of the click.
sleep 0.6
$TMUX2 send-keys -l "$(printf '\033[<2;12;21M\033[<2;12;21m')"
n=0
until [ "$($TMUX display-message -p '#{window_name}')" = w1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "select-window -t = did not select the second window"
	sleep 0.1
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
