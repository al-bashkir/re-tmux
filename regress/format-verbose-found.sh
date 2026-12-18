#!/bin/sh

# The verbose log of a format (display-message -v) says "found #{}:" before the
# text of a #{...} that it expands, as tmux 3.8 does. It is not the length of the
# text in place of the braces.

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

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 40 -y 5 cat || fail "new-session failed"

got=$($TMUX display-message -v -p '[#{session_name}]') || fail "display-message failed"
want="# expanding format: [#{session_name}]
# found #{}: session_name
# format 'session_name' found: a
# replaced 'session_name' with 'a'
# result is: [a]
[a]"
[ "$got" = "$want" ] || fail "got '$got', want '$want'"

got=$($TMUX display-message -v -p '[#{?1,a,b}]') || fail "display-message failed"
case $got in
*"# found #{}: ?1,a,b"*) ;;
*) fail "no 'found #{}: ?1,a,b' in '$got'" ;;
esac

stop_server $TMUX || fail "the server does not stop"
exit 0
