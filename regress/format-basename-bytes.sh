#!/bin/sh

# #{b:...} gives the last part of a path with its bytes as they are, also when
# they are not valid UTF-8 (the bytes \200 and \351), as tmux 3.8 does.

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

# check NAME PATH WANT: #{b:} of an option that holds PATH, read back as bytes.
check()
{
	$TMUX set -g @bad "$2" || fail "$1: set failed"
	got=$($TMUX display-message -p '[#{b:@bad}]' | od -An -v -tx1 | tr -d ' \n')
	want=$(printf '%s\n' "$3" | od -An -v -tx1 | tr -d ' \n')
	[ "$got" = "$want" ] || fail "$1: got '$got', want '$want'"
}

check "ascii" "/usr/xy" "[xy]"
check "200" "$(printf '/usr/x\200y')" "$(printf '[x\200y]')"
check "351" "$(printf '/usr/x\351y/')" "$(printf '[x\351y]')"

stop_server $TMUX || fail "the server does not stop"
exit 0
