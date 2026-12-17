#!/bin/sh

# While the configuration file loads, a command with no client of its own gets the working
# directory of the first client (the one that started the server). If that client is lost before
# the load ends, the commands that follow use the home directory, as in tmux 3.8.

PATH=/bin:/usr/bin:$PATH
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
HOME="$OUT/home"
export TMUX_TMPDIR HOME
TMUX="$TEST_TMUX -Ltest -f$OUT/conf"

cleanup()
{
	cd /
	[ -n "$pid" ] && kill -9 "$pid" 2>/dev/null
	$TMUX kill-server 2>/dev/null
	rm -rf "$OUT"
}
pid=
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

mkdir "$OUT/home" "$OUT/start" || exit 1
printf 'new-session -d -s keep\nrun-shell "touch %s/ready"\nrun-shell "sleep 2"\nnew-session -d -s cfgsess\nrun-shell "touch %s/done"\n' \
	"$OUT" "$OUT" >"$OUT/conf" || exit 1

# wait_for COMMAND: run COMMAND until it works (at most 10 s).
wait_for()
{
	n=0
	until "$@" >/dev/null 2>&1; do
		n=$((n + 1))
		[ $n -le 200 ] || return 1
		sleep 0.05
	done
}

# start: the first client runs in the directory "start" and waits for the configuration.
start()
{
	rm -f "$OUT/ready" "$OUT/done"
	(cd "$OUT/start" && exec $TMUX new-session -d -s first 'sleep 100') &
	pid=$!
	# The file starts with a command that makes this file: the first client is known.
	wait_for test -f "$OUT/ready" || fail "the configuration did not start"
}

# The first client stays: the session of the file has its directory.
start
wait_for test -f "$OUT/done" || fail "the configuration did not end (client kept)"
path=$($TMUX display-message -p -t cfgsess '#{session_path}')
[ "$path" = "$OUT/start" ] || fail "client kept: the directory is '$path'"
wait "$pid"
pid=
stop_server $TMUX || fail "the server does not stop"

# The first client is lost before the file ends: the session has the home directory.
start
kill -9 "$pid"
wait "$pid" 2>/dev/null
pid=
wait_for test -f "$OUT/done" || fail "the configuration did not end (client lost)"
path=$($TMUX display-message -p -t cfgsess '#{session_path}')
[ "$path" = "$OUT/home" ] || fail "client lost: the directory is '$path'"
stop_server $TMUX || fail "the server does not stop"
exit 0
