#!/bin/sh

# PWD keeps its bytes when they are not valid UTF-8 (here 0x80 and 0xe9): the directory of a new
# session is the PWD of the client, with the link in it, if PWD names the directory that the
# client is in, as in tmux 3.8.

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

mkdir "$DIR/real" || exit 1

# check NAME BYTE: a link with the byte in its name, and PWD that has it.
check()
{
	link="$DIR/l$2k"
	ln -s real "$link" || exit 1
	stop_server $TMUX
	cd "$link" || exit 1
	PWD=$link $TMUX new-session -d -s t 'sleep 100' || fail "$1: new-session failed"
	got=$($TMUX display-message -p -t t '#{session_path}')
	[ "$got" = "$link" ] || fail "$1: the directory is '$(printf '%s' "$got" | cat -v)', want '$(printf '%s' "$link" | cat -v)'"
}

check ascii a
check 200 "$(printf '\200')"
check 351 "$(printf '\351')"
exit 0
