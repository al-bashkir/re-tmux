#!/bin/sh
# Fails on tmux 3.8 on purpose: there the print of wait-for -E -v sees its own events.

# wait-for -E -v for an event that its own print makes: the print of the event
# goes into view mode, which changes the mode of the pane. The waiter prints
# that one event and goes on.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export TERM LC_ALL
. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
stop_server $TMUX
stop_server $TMUX2
trap '$TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null' EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -x 80 -y 24 'exec sleep 100' || exit 1
$TMUX split-window -d 'exec sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX bind -n F5 'wait-for -E -v pane-mode-changed ; set -g @after done' || exit 1
$TMUX2 new-session -d -x 80 -y 24 "$TMUX attach" || exit 1
wait_for_clients 1 $TMUX || fail "no client"
$TMUX2 send-keys F5 || exit 1
waiting() { [ "$($TMUX wait-for -E -l pane-mode-changed | wc -l)" -eq 1 ]; }
wait_until waiting || fail "no waiter"

$TMUX copy-mode -t 0.1 || exit 1
wait_for_output done $TMUX show -gqv @after || fail "the command did not go on"
$TMUX display-message -p alive >/dev/null || fail "no server"
lines=$($TMUX capture-pane -p -M -t 0.0 | grep -c '^pane=')
[ "$lines" -eq 1 ] || fail "the event was printed $lines times"

exit 0
