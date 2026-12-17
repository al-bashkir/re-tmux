#!/bin/sh

# A client cannot attach from the terminal that a server keeps as its standard
# input, output or error (a server started with -D in a terminal): the attach
# command fails with "can't use" and the tty name.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"
. ./regress-common.inc

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# attach_in_server_tty FD: start a server with -D in an outer pane, with only
# the standard fd FD of the server on the terminal of the pane (the others are
# /dev/null), run attach in the same pane, and wait for the error text that it
# prints.
attach_in_server_tty()
{
	rm -f "$OUT/result"
	case $1 in
	in) redir=">/dev/null 2>&1" ;;
	out) redir="</dev/null 2>/dev/null" ;;
	err) redir="</dev/null >/dev/null" ;;
	esac
	sock="$OUT/tmux-$(id -u)/test"
	# set -m: a job in the background keeps its standard input. The pane
	# waits (at most 5 s) until the server has made its socket.
	$TMUX2 new-session -d -s o -x 80 -y 24 \
		"set -m; $TMUX -D $redir & n=0; until [ -S $sock ] || [ \$n -ge 50 ]; do n=\$((n + 1)); sleep 0.1; done; $TMUX new-session -d -s s sleep 100; TERM=xterm $TMUX attach -t s >$OUT/result 2>&1; sleep 100" ||
		fail "$1: outer new-session failed"
	n=0
	until grep -q "can't use" "$OUT/result" 2>/dev/null; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1: no error text: $(cat "$OUT/result" 2>/dev/null)"
		sleep 0.1
	done
	stop_server $TMUX2
	stop_server $TMUX
}

attach_in_server_tty in
attach_in_server_tty out
attach_in_server_tty err

exit 0
