#!/bin/sh

# SIGUSR2 starts and stops the log of the server. The first signal makes the file
# tmux-server-PID.log in the directory where the server started, with "log opened" as its first
# line. The log grows when a client uses the server. The second signal puts "server_signal: User
# defined signal 2" and "log closed" at the end, and after that the file does not grow any more.
# Only the text before the position in the source is compared: the log lines of retmux end with it.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX="$TEST_TMUX -f/dev/null -S $DIR/sock"

cleanup()
{
	stop_server $TMUX
	cd /
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# wait_log TEXT: wait (at most 10 s) until the log has a line that starts with TEXT after its time.
wait_log()
{
	n=0
	until grep -q "^[0-9.]* $1" "$LOG" 2>/dev/null; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "no '$1' in the log"
		sleep 0.1
	done
}

stop_server $TMUX
# The server keeps the directory where it starts.
cd "$DIR" || exit 1
$TMUX new-session -d 'sleep 100' || fail "new-session failed"
pid=$($TMUX display-message -p '#{pid}')
[ -n "$pid" ] || fail "no pid"
LOG="$DIR/tmux-server-$pid.log"
[ ! -e "$LOG" ] || fail "a log before the signal"

kill -USR2 "$pid" || fail "kill failed"
wait_log "log opened"
[ "$(sed -n '1s/^[0-9.]* //p' "$LOG" | cut -c1-10)" = "log opened" ] || fail "the first line is not 'log opened'"

# A command makes lines in the open log (the peer of the client).
$TMUX display-message -p x >/dev/null || fail "display-message failed"
grep -q "^[0-9.]* add peer " "$LOG" || fail "no line of the client in the log"

kill -USR2 "$pid" || fail "second kill failed"
wait_log "log closed"
# The signal is in the log when the log is open: the one before the last line.
[ "$(tail -n 2 "$LOG" | sed -n '1s/^[0-9.]* //p' | cut -c1-36)" = "server_signal: User defined signal 2" ] || fail "no signal line before the last line"
[ "$(tail -n 1 "$LOG" | sed 's/^[0-9.]* //' | cut -c1-10)" = "log closed" ] || fail "the last line is not 'log closed'"

# The log is closed: a command adds no line.
lines=$(wc -l <"$LOG")
$TMUX display-message -p x >/dev/null || fail "second display-message failed"
[ "$(wc -l <"$LOG")" = "$lines" ] || fail "the log grew after it was closed"
exit 0
