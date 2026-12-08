#!/bin/sh

# The error of a command that if-shell and run-shell -C make from their
# argument shows the bytes of the text as they are, also when they
# are not valid UTF-8: "unknown command: x<0x80>y", as in tmux 3.8.
# (The byte 0xff is not used: the lexer of tmux 3.8 takes it as the end of a
# command string.)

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
	check "unknown command: $bad" $TMUX if-shell -F 1 "$bad"
	check "unknown command: $bad" $TMUX if-shell -F 0 x "$bad"
	check "unknown command: $bad" $TMUX if-shell true "$bad"
	check "unknown command: $bad" $TMUX run-shell -C "$bad"
done

$TMUX has-session -t main || fail "the server has gone"
exit 0
