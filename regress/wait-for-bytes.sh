#!/bin/sh

# The error of wait-for -U for a channel that is not locked shows the name of
# the channel as it is, also when it is not valid UTF-8: "channel x<0x80>y not
# locked", as in tmux 3.8. The name is the same channel when it is given again:
# a channel with such a name can be locked and then unlocked.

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

# check WANT COMMAND...: the output of the command is WANT and a newline.
check() {
	want=$1
	shift
	"$@" >"$DIR/out" 2>&1
	printf '%s\n' "$want" >"$DIR/want"
	cmp -s "$DIR/out" "$DIR/want" || fail "$*: got $(od -c <"$DIR/out" | head -3)"
}

for bad in "$(printf 'x\200y')" "$(printf 'x\351y')" "$(printf 'x\303y')"; do
	check "channel $bad not locked" $TMUX wait-for -U "$bad"
	$TMUX wait-for -L "$bad" || fail "lock $bad"
	$TMUX wait-for -U "$bad" || fail "unlock $bad"
	check "channel $bad not locked" $TMUX wait-for -U "$bad"
done

$TMUX has-session -t main || fail "the server has gone"
exit 0
