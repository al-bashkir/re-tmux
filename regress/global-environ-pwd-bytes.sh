#!/bin/sh

# PWD of the global environment keeps its bytes when the directory of the server has bytes that are
# not valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: with PWD in the environment of the server,
# and without it (the server asks the system for the directory).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# check NAME BYTE: a directory with the byte in its name, a server started in it.
check()
{
	dir="$DIR/d$2x"
	mkdir "$dir" || exit 1
	cd "$dir" || exit 1

	stop_server $TMUX
	env PWD="$dir" $TMUX new-session -d -s t 'sleep 100' || fail "$1: new-session failed"
	got=$($TMUX show-environment -g PWD)
	[ "$got" = "PWD=$dir" ] || fail "$1: with PWD: '$(printf '%s' "$got" | cat -v)', want '$(printf '%s' "$dir" | cat -v)'"

	stop_server $TMUX
	env -u PWD $TMUX new-session -d -s t 'sleep 100' || fail "$1: new-session failed, no PWD"
	got=$($TMUX show-environment -g PWD)
	[ "$got" = "PWD=$dir" ] || fail "$1: no PWD: '$(printf '%s' "$got" | cat -v)', want '$(printf '%s' "$dir" | cat -v)'"
	cd "$DIR" || exit 1
}

check ascii a
check 200 "$(printf '\200')"
check 351 "$(printf '\351')"
exit 0
