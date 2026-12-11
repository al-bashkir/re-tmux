#!/bin/sh

# The directory of a client and the PWD of the global environment of the server: PWD that names
# a directory that is not there gives the real directory (tmux 3.8 find_cwd), and a directory that
# is gone gives no PWD in the global environment and the home directory for a new session.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
HOME="$DIR/home"
export TMUX_TMPDIR HOME
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	cd "$DIR" 2>/dev/null
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

mkdir "$DIR/home" "$DIR/real" "$DIR/other" || exit 1
ln -s real "$DIR/link" || exit 1

# check NAME PWD WANT: a server and a session started in the directory with this PWD; the
# directory of the session and PWD of the global environment are the wanted one.
check()
{
	stop_server $TMUX
	cd "$DIR/link" || exit 1
	PWD=$2 $TMUX new-session -d -s t 'sleep 100' || fail "$1: new-session failed"
	got=$($TMUX display-message -p -t t '#{session_path}')
	[ "$got" = "$3" ] || fail "$1: session_path '$got', want '$3'"
	got=$($TMUX show-environment -g PWD)
	[ "$got" = "PWD=$3" ] || fail "$1: PWD '$got', want 'PWD=$3'"
}

# PWD names a directory that is not there: the real directory.
check missing "$DIR/not-there" "$DIR/real"
# PWD names a file: the real directory.
: >"$DIR/file"
check file "$DIR/file" "$DIR/real"
# PWD is a link to the directory, with a link in the middle of it: kept.
check link "$DIR/link" "$DIR/link"
check link-slash "$DIR/link/" "$DIR/link/"

# The directory is gone: the new session has the home directory, and the global environment keeps
# the PWD that it got (none if there was none).
stop_server $TMUX
mkdir "$DIR/gone" || exit 1
cd "$DIR/gone" || exit 1
rmdir "$DIR/gone" || exit 1
PWD="$DIR/gone" $TMUX new-session -d -s t 'sleep 100' || fail "gone: new-session failed"
got=$($TMUX display-message -p -t t '#{session_path}')
[ "$got" = "$DIR/home" ] || fail "gone: session_path '$got', want '$DIR/home'"
got=$($TMUX show-environment -g PWD 2>&1)
[ "$got" = "PWD=$DIR/gone" ] || fail "gone: PWD '$got'"
stop_server $TMUX
env -u PWD $TMUX new-session -d -s t 'sleep 100' || fail "gone, no PWD: new-session failed"
got=$($TMUX display-message -p -t t '#{session_path}')
[ "$got" = "$DIR/home" ] || fail "gone, no PWD: session_path '$got', want '$DIR/home'"
got=$($TMUX show-environment -g PWD 2>&1)
[ "$got" = "unknown variable: PWD" ] || fail "gone, no PWD: PWD '$got'"
exit 0
