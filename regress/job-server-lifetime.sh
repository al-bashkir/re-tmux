#!/bin/sh

# The server with no session and no client waits for the jobs that it should
# wait for (those that are not run-shell -b) and then ends. A job that runs in
# the background does not keep the server: the server ends and sends SIGTERM
# to the process of the job. A job whose process has ended is not sent a
# signal, and the process that it started goes on. The jobs read a fifo and
# end when the script opens it for writing and closes it again.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

# The commands run in this directory (the server starts here).
cd "$OUT" || exit 1
mkfifo f || exit 1

fail()
{
	echo "$*" >&2
	exit 1
}

# release: the jobs that wait for the fifo end.
release()
{
	exec 3<>f
	exec 3>&-
}

cleanup()
{
	release
	$TMUX kill-server 2>/dev/null || true
	for p in pid1 pid2 pid3; do
		[ -s "$p" ] && kill "$(cat "$p")" 2>/dev/null
	done
	cd / && rm -rf "$OUT"
}
trap cleanup EXIT

# wait_file FILE: wait until FILE has something in it.
wait_file()
{
	n=0
	until [ -s "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1 is empty"
		sleep 0.1
	done
}

# server_state: "up" if the server runs, "no sessions" if it runs with no
# session, "gone" if it does not.
server_state()
{
	out=$($TMUX list-sessions 2>&1)
	case $out in
	"no server running"*) echo gone ;;
	"") echo "no sessions" ;;
	*) echo up ;;
	esac
}

# wait_server WANT: wait until the state of the server is WANT.
wait_server()
{
	n=0
	until [ "$(server_state)" = "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the server is '$(server_state)', want '$1'"
		sleep 0.1
	done
}

# wait_gone PID: wait until the process has ended.
wait_gone()
{
	n=0
	while kill -0 "$1" 2>/dev/null; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "process $1 did not end"
		sleep 0.1
	done
}

# A job that is not in the background keeps the server, after the last session
# has gone, until it ends.
$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX if-shell -b 'echo $$ >pid1; cat f' 'display-message x' || fail "if-shell failed"
wait_file pid1
$TMUX kill-session -t s || fail "kill-session failed"
wait_server "no sessions"
sleep 1
[ "$(server_state)" = "no sessions" ] || fail "the server did not wait for the job"
release
wait_server gone
wait_gone "$(cat pid1)"

# A job in the background does not keep the server, and the server sends
# SIGTERM to its process.
$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX run-shell -b 'echo $$ >pid2; exec cat f' || fail "run-shell failed"
wait_file pid2
$TMUX kill-session -t s || fail "kill-session failed"
wait_server gone
wait_gone "$(cat pid2)"

# A job whose process has ended: no signal, so the process that it started
# (it holds the pipe) goes on.
$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX run-shell -b 'cat f & echo $! >pid3' || fail "run-shell failed"
wait_file pid3
sleep 1
$TMUX kill-session -t s || fail "kill-session failed"
wait_server gone
kill -0 "$(cat pid3)" 2>/dev/null || fail "the process of the ended job was stopped"
release
wait_gone "$(cat pid3)"

exit 0
