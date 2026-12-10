#!/bin/sh

# The TERM of a client keeps its bytes, also when they are not valid UTF-8 (here
# 0x80 and 0xe9): #{client_termname} has them as they are, as in tmux 3.8. The
# client is a control client, which does not read the terminal database.

PATH=/bin:/usr/bin
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
IN=$DIR/in
OUT=$DIR/out
PID=

cleanup()
{
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s t -x 40 -y 10 sleep 100 || fail "new-session failed"

# check NAME TERM: a control client with this TERM gives it back as its terminal name.
check()
{
	mkfifo "$IN"
	: >"$OUT"
	TERM=$2 $TMUX -C attach-session -t t <"$IN" >"$OUT" 2>&1 &
	PID=$!
	exec 3>"$IN"
	echo 'display-message -p "<#{client_termname}>"' >&3
	want="<$2>"
	n=0
	until LC_ALL=C grep -qxF -- "$want" "$OUT"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: missing '$want': $(cat -v "$OUT")"
		sleep 0.1
	done
	exec 3>&-
	wait "$PID"
	PID=
	rm "$IN"
}

check "ascii" "xyz"
check "200" "$(printf 'x\200y')"
check "351" "$(printf 'x\351y')"

$TMUX has-session -t t || fail "the server has gone"
exit 0
