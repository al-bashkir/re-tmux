#!/bin/sh

# A client that attaches with -CC and has an input that is not a terminal cannot read the mode of
# the terminal: it prints "tcgetattr failed: REASON" and ends with the status 1, and it does not
# make a client in the server.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX_TMPDIR=$DIR
export TMUX_TMPDIR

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

$TMUX new-session -d -x80 -y24 -s main 'sleep 100' || fail "new-session failed"

$TMUX -CC attach </dev/null >"$DIR/out" 2>"$DIR/err"
[ $? -eq 1 ] || fail "the status is not 1"
printf 'tcgetattr failed: Inappropriate ioctl for device\n' >"$DIR/want"
cmp -s "$DIR/want" "$DIR/err" || fail "got '$(cat -v "$DIR/err")'"
[ ! -s "$DIR/out" ] || fail "output: $(cat -v "$DIR/out")"
exit 0
