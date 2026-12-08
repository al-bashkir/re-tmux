#!/bin/sh

# The error of a flag that is not a letter or a digit has the byte of the flag as
# it is, also when it is not valid UTF-8: "command new-window: invalid flag -x",
# as in tmux 3.8. The client prints the error as the bytes of the text.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap "rm -rf $DIR; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX new -d -x40 -y10 -s main cat || fail "new"

# check FLAG: the error has the byte FLAG.
check() {
	$TMUX new-window "-$1" >"$DIR/out" 2>&1 && fail "$(printf '%s' "$1" | od -c | head -1): not refused"
	printf 'command new-window: invalid flag -%s\n' "$1" >"$DIR/want"
	cmp -s "$DIR/out" "$DIR/want" || fail "flag $(printf '%s' "$1" | od -c | head -1): got $(od -c <"$DIR/out" | head -3)"
}

check "$(printf '\377')"
check "$(printf '\200')"
check "$(printf '\351')"
check "_"

$TMUX has-session -t main || fail "the server has gone"
exit 0
