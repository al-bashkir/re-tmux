#!/bin/sh

# The texts that run-shell makes from its arguments show the bytes of the
# arguments as they are, also when they are not valid UTF-8: a format argument
# (#{1}) in the command, the text "'cmd' returned N" after the output, and the
# error "invalid delay time: X", as in tmux 3.8. (The byte 0xff is not used:
# the lexer of tmux 3.8 takes it as the end of a command string.)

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
	# The format arguments are the formats 1, 2 and so on in the command.
	check "$bad" $TMUX run-shell "printf '%s' '#{1}'" "$bad"
	check "a${bad}b" $TMUX run-shell "printf '%s%s' 'a' '#{2}'; printf b" x "$bad"
	# The text after the output has the command as it is.
	check "'exit 3 # $bad' returned 3" $TMUX run-shell "exit 3 # $bad"
	check "'kill -9 \$\$ # $bad' terminated by signal 9" $TMUX run-shell "kill -9 \$\$ # $bad"
	# The error of a delay that is not a number.
	check "invalid delay time: $bad" $TMUX run-shell -d "$bad" true
done

$TMUX has-session -t main || fail "the server has gone"
exit 0
