#!/bin/sh

# The directory of a new session is the PWD of the client, so that a link in the path is kept, if
# PWD names the directory that the client is in. If PWD names another directory, the directory
# of the client is used (find_cwd of tmux 3.8).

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

mkdir "$DIR/real" "$DIR/other" || exit 1
ln -s real "$DIR/link" || exit 1

# check NAME WANT PWD: start a session in the link with this PWD, and see its directory.
check()
{
	stop_server $TMUX
	cd "$DIR/link" || exit 1
	PWD=$3 $TMUX new-session -d -s t 'sleep 100' || fail "$1: new-session failed"
	got=$($TMUX display-message -p -t t '#{session_path}')
	[ "$got" = "$2" ] || fail "$1: the directory is '$got', want '$2'"
}

# PWD is the link: the link is kept.
check link "$DIR/link" "$DIR/link"
# PWD is not set: the directory is the real one.
check unset "$DIR/real" ""
# PWD is another directory: the real one.
check other "$DIR/real" "$DIR/other"
exit 0
