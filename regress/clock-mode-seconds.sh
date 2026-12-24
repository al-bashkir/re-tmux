#!/bin/sh

# The clock-mode-style option may be 12-with-seconds or 24-with-seconds: the
# clock shows the seconds, and it changes every second.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The text of the clock, as the client of the inner server shows it (the pane
# is too small for the big digits).
text() { $TMUX capturep -p | tr -s ' \n' ' ' | sed 's/^ //; s/ $//'; }
# Show the clock with the style $1.
show() {
	$TMUX2 send-keys q
	$TMUX2 set -w clock-mode-style "$1" || exit 1
	$TMUX2 clock-mode || exit 1
	sleep 1.2
}

$TMUX2 new -d -x20 -y3 'sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX new -d -x20 -y3 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1

show 24
got=$(text)
echo "$got" | grep -Eq '^[0-9]{2}:[0-9]{2}$' || fail "24: '$got'"

show 12
got=$(text)
echo "$got" | grep -Eq '^[0-9]{1,2}:[0-9]{2} [AP]M$' || fail "12: '$got'"

show 24-with-seconds
got=$(text)
echo "$got" | grep -Eq '^[0-9]{2}:[0-9]{2}:[0-9]{2}$' || fail "24-with-seconds: '$got'"
i=0
while [ "$(text)" = "$got" ]; do
	i=$((i + 1))
	[ $i -lt 50 ] || fail "24-with-seconds does not change: '$got'"
	sleep 0.1
done

show 12-with-seconds
got=$(text)
echo "$got" | grep -Eq '^[0-9]{1,2}:[0-9]{2}:[0-9]{2} [AP]M$' || fail "12-with-seconds: '$got'"

$TMUX2 set -w clock-mode-style bad 2>/dev/null && fail "bad value accepted"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
