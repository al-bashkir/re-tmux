#!/bin/sh

# A terminal with a clear string of less than two bytes (here set with
# terminal-overrides for vt100: one byte, no byte, and an escape byte alone)
# attaches and the server stays, as in tmux 3.8. (The server looks at the first
# two bytes of the string to find out if the terminal is like a VT100.)

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX2 new-session -d -s o -x 80 -y 24 sleep 100 || fail "outer new-session failed"

# check OVERRIDE: a client with TERM=vt100 and the override attaches.
check()
{
	$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "$1: new-session failed"
	$TMUX set -as terminal-overrides "$1" || fail "$1: set failed"
	$TMUX2 new-window -d "env TERM=vt100 $TMUX attach-session -t s" ||
		fail "$1: outer window failed"
	n=0
	until [ "$($TMUX list-clients -F x 2>/dev/null)" = x ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the client did not attach"
		sleep 0.1
	done
	[ "$($TMUX display-message -p alive 2>/dev/null)" = alive ] ||
		fail "$1: the server does not answer"
	$TMUX detach-client -a -s s 2>/dev/null
	$TMUX detach-client -s s 2>/dev/null
	stop_server $TMUX || fail "$1: the server does not stop"
}

check 'vt100:clear=x'
check 'vt100:clear='
check 'vt100:clear=\E'

exit 0
