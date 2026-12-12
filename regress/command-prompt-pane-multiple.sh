#!/bin/sh

# command-prompt -P with more than one prompt (-p one,two): the prompt of the
# pane shows the next prompt, with its input, after Enter, and the template
# runs with all the answers after the last one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The last row of the pane is the line before the status line.
row() { $TMUX2 capture-pane -p | sed -n 9p; }
# wait_row TEXT: wait (at most 10 s) until the prompt row has TEXT.
wait_row() {
	n=0
	while [ "$(row)" != "$1" ]; do
		[ $n -lt 100 ] || fail "row '$(row)' (wanted '$1')"
		sleep 0.1
		n=$((n + 1))
	done
}

$TMUX new -d -x60 -y10 -s s cat || exit 1
$TMUX set -s escape-time 0 || exit 1
$TMUX set -g @r none || exit 1
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
while [ -z "$($TMUX list-clients -F x)" ]; do
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
	n=$((n + 1))
done

$TMUX command-prompt -P -b -p 'one,two' -I 'a,b' "set -g @r '%1-%2'" || fail "command-prompt -P"
wait_row 'one a'
$TMUX2 send-keys Enter
wait_row 'two b'
[ "$($TMUX show -gqv @r)" = none ] || fail "template run too early: '$($TMUX show -gqv @r)'"
$TMUX2 send-keys -l X
wait_row 'two bX'
$TMUX2 send-keys Enter
n=0
while [ "$($TMUX show -gqv @r)" != a-bX ]; do
	[ $n -lt 100 ] || fail "template not run: '$($TMUX show -gqv @r)'"
	sleep 0.1
	n=$((n + 1))
done
[ "$(row)" != 'two bX' ] || fail "prompt still open after the last Enter"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
