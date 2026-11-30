#!/bin/sh

# Toggling no-output on a control client that has output blocks queued (its
# output is not read) must not leave the blocks behind: the client has to
# exit when its input ends and its output is read.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
# The control client reads nothing from its output for 3 seconds and gets its
# end of input after 4.
(sleep 4) | timeout 30 $TMUX -C attach 2>&1 | (sleep 3; cat >/dev/null) &
sleep 1
name=$($TMUX list-clients -F '#{client_name}' | head -1)
[ -n "$name" ] || fail "no control client"

# Much more output than the pipe holds, so blocks are queued for the client.
$TMUX respawn-pane -k 'yes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | head -n 20000; sleep 100' || fail "respawn-pane"
sleep 1
$TMUX refresh-client -t "$name" -f no-output || fail "refresh-client"

# After the input has ended and the output is read the client goes away.
i=0
while [ $i -lt 12 ]; do
	[ -z "$($TMUX list-clients 2>/dev/null)" ] && break
	sleep 1
	i=$((i + 1))
done
[ $i -lt 12 ] || fail "control client still attached after 12 seconds"

$TMUX kill-server 2>/dev/null
wait
exit 0
