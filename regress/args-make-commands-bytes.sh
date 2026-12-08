#!/bin/sh

# The text of the commands that if-shell and run-shell -C make from their
# argument keeps the bytes that are not valid UTF-8, as in tmux 3.8: a message
# that such a command prints has the same bytes as the argument.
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
	"$@" >"$DIR/out" 2>&1 || fail "$*: failed: $(od -c <"$DIR/out" | head -3)"
	printf '%s\n' "$want" >"$DIR/want"
	cmp -s "$DIR/out" "$DIR/want" || fail "$*: got $(od -c <"$DIR/out" | head -3)"
}

for bad in "$(printf 'x\200y')" "$(printf 'x\351y')" "$(printf 'x\303y')"; do
	check "$bad" $TMUX if-shell -F 1 "display-message -p $bad"
	check "$bad" $TMUX if-shell -F 0 "display-message -p no" "display-message -p $bad"
	check "$bad" $TMUX if-shell true "display-message -p $bad"
	check "$bad" $TMUX run-shell -C "display-message -p $bad"
	check "$bad" $TMUX run-shell -C "display-message -p '$bad'"
done

$TMUX has-session -t main || fail "the server has gone"
exit 0
