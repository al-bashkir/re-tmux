#!/bin/sh

# A SHELL that is empty or is not an absolute path is not used, as in tmux 3.8: the client goes on,
# and default-shell is an absolute path (the shell of the password entry, or /bin/sh).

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
	cd /
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# A client that stops on a panic leaves a file in the directory where it runs.
cd "$DIR" || exit 1

# start VALUE: start a server whose SHELL is VALUE, and check default-shell.
start()
{
	stop_server $TMUX
	SHELL="$1" $TMUX new-session -d -s t 'sleep 100' ||
		fail "SHELL='$1': new-session failed"
	got=$($TMUX show-options -gv default-shell)
	case "$got" in
	/*) ;;
	*) fail "SHELL='$1': default-shell is '$got'" ;;
	esac
	[ -x "$got" ] || fail "SHELL='$1': default-shell '$got' cannot be run"
}

start ""
start "sh"
exit 0
