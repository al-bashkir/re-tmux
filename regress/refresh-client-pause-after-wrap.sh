#!/bin/sh

# The age of pause-after is a number of seconds that the server keeps in
# milliseconds in an unsigned int. A number of seconds that is too big for it
# wraps, as it does in tmux 3.8, and the server goes on: 4294968 seconds is
# 4294968000 milliseconds, which is 704 after the wrap, and shows as 0 seconds.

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

# check NAME REFRESH-FLAGS EXPECTED: a control client with these flags gives
# this text as #{client_flags}.
check()
{
	mkfifo "$IN"
	: >"$OUT"
	$TMUX -C attach-session -t t <"$IN" >"$OUT" 2>&1 &
	PID=$!
	exec 3>"$IN"
	echo "refresh-client -f $2" >&3
	echo 'list-clients -F "<#{client_flags}>"' >&3
	want="<$3>"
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

check "in range" "pause-after=4294967" \
	"attached,focused,control-mode,pause-after=4294967,UTF-8"
check "wrapped" "pause-after=4294968" \
	"attached,focused,control-mode,pause-after=0,UTF-8"

$TMUX has-session -t t || fail "the server has gone"
exit 0
