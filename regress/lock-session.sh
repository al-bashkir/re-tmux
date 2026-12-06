#!/bin/sh

# lock-session, lock-client and lock-server send the lock-command of the
# session of each client to that client, and the client runs it with the
# shell. A control client is not locked. lock-after-time locks the session of
# an attached client after that many seconds. The lock-command of each
# session appends its name to a file, so the file says which clients were
# locked. The clients run in windows of a second server.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

D=$(mktemp -d) || exit 1
LOG=$D/log
: >"$LOG"

cleanup() {
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$D"
}
fail() {
	echo "$1"
	cleanup
	exit 1
}
trap cleanup 0

# The names in the log, sorted, on one line.
locked() { sort "$LOG" | tr '\n' ' '; }

# Wait for the log to say $1, then empty it.
wait_locked() {
	n=0
	while [ "$(locked)" != "$1" ]; do
		n=$((n + 1))
		[ $n -gt 60 ] && fail "$2: expected '$1', got '$(locked)'"
		sleep 0.2
	done
	: >"$LOG"
}

# Wait until the sorted sessions of the clients are $1.
wait_clients() {
	n=0
	while [ "$($TMUX lsc -F '#{client_session}' 2>/dev/null | sort | tr '\n' ' ')" != "$1" ]; do
		n=$((n + 1))
		[ $n -gt 60 ] && fail "clients: expected '$1'"
		sleep 0.2
	done
}

$TMUX new -d -s a 'sleep 100' || fail "new a failed"
$TMUX new -d -s b 'sleep 100' || fail "new b failed"
$TMUX set -t a lock-command "echo a >>$LOG" || fail "set a failed"
$TMUX set -t b lock-command "echo b >>$LOG" || fail "set b failed"

$TMUX2 new -d -s outer "$TEST_TMUX -f/dev/null -Ltest attach -t a" || fail "attach a failed"
$TMUX2 new-window "$TEST_TMUX -f/dev/null -Ltest attach -t b" || fail "attach b failed"
wait_clients "a b "

# lock-session locks the clients of that session only.
$TMUX lock-session -t a || fail "lock-session a failed"
wait_locked "a " "lock-session a"
$TMUX lock-session -t b || fail "lock-session b failed"
wait_locked "b " "lock-session b"

# A locked client is unlocked when its command has run: it is still attached.
wait_clients "a b "

# lock-client locks one client.
client=$($TMUX lsc -F '#{client_name} #{client_session}' | grep ' b$' | cut -d' ' -f1)
[ -n "$client" ] || fail "no client on b"
$TMUX lock-client -t "$client" || fail "lock-client failed"
wait_locked "b " "lock-client"

# lock-server locks all the clients.
$TMUX lock-server || fail "lock-server failed"
wait_locked "a b " "lock-server"

# A control client is not locked: the command of a runs once, for the client
# with a terminal.
sleep 100 | $TMUX -C attach -t a >/dev/null 2>&1 &
wait_clients "a a b "
$TMUX lock-session -t a || fail "lock-session with control client failed"
wait_locked "a " "lock-session with control client"
sleep 1
[ "$(locked)" = "" ] || fail "control client was locked: '$(locked)'"
# lock-after-time locks the session of a client that attached.
$TMUX new -d -s c 'sleep 100' || fail "new c failed"
$TMUX set -t c lock-command "echo c >>$LOG" || fail "set c failed"
$TMUX set -t c lock-after-time 1 || fail "set lock-after-time failed"
$TMUX2 new-window "$TEST_TMUX -f/dev/null -Ltest attach -t c" || fail "attach c failed"
n=0
while [ "$(sort -u "$LOG" | tr '\n' ' ')" != "c " ]; do
	n=$((n + 1))
	[ $n -gt 60 ] && fail "lock-after-time: expected 'c ', got '$(locked)'"
	sleep 0.2
done
# The timer starts again after each lock, so the command can run more than
# once; no other session is locked.
sleep 2
[ "$(sort -u "$LOG" | tr '\n' ' ')" = "c " ] || fail "lock-after-time locked another session: '$(locked)'"

exit 0
