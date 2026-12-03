#!/bin/sh

# A session with destroy-unattached is destroyed when its only client is
# suspended (a suspended client does not count as attached). The client must
# not keep a pointer to the session: it has no session afterwards (tmux
# 72c5037f06 "Correctly clear clients referring to a session with
# destroy-unattached"). The client runs in a pane of a second server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -s keep 'sleep 100' || fail "new keep failed"
$TMUX new -d -s victim 'sleep 100' || fail "new victim failed"
$TMUX2 new -d "$TEST_TMUX -f/dev/null -Ltest attach -t victim" || fail "attach failed"
n=0
while [ "$($TMUX lsc -F '#{client_session}' 2>/dev/null)" != victim ]; do
	n=$((n + 1))
	[ $n -gt 50 ] && fail "no client on victim"
	sleep 0.2
done
client=$($TMUX lsc -F '#{client_name}')

$TMUX suspend-client -t "$client" || fail "suspend-client failed"
got=$($TMUX display-message -p -c "$client" '#{client_session}')
[ "$got" = victim ] || fail "suspended client not on victim: '$got'"

# The destroy-unattached check runs when a client is lost: use a control client.
$TMUX set -t victim destroy-unattached on || fail "set failed"
echo | $TMUX -C attach -t keep >/dev/null 2>&1
sleep 1

$TMUX has-session -t victim 2>/dev/null && fail "victim still exists"
# The client is still there but it has no session.
got=$($TMUX display-message -p -c "$client" '#{client_session}' 2>&1)
[ -z "$got" ] || fail "expected no session: '$got'"
$TMUX has-session -t keep || fail "keep is gone"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
