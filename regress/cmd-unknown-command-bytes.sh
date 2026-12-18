#!/bin/sh

# The error "unknown command: NAME" has the bytes of the name as they are, also
# when they are not valid UTF-8, as in tmux 3.8. This holds for a command that
# the client sends in its arguments and for list-commands.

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

# check NAME COMMAND...: the command fails with "unknown command: NAME".
check() {
	name=$1
	shift
	"$@" >"$DIR/out" 2>&1 && fail "$*: not refused"
	printf 'unknown command: %s\n' "$name" >"$DIR/want"
	cmp -s "$DIR/out" "$DIR/want" || fail "$(printf '%s' "$name" | od -c | head -1): got $(od -c <"$DIR/out" | head -3)"
}

for name in "$(printf 'x\377y')" "$(printf 'x\200y')" "$(printf '\351')" "$(printf 'n\303')" bogus; do
	check "$name" $TMUX "$name"
	check "$name" $TMUX "$name" arg -x
	check "$name" $TMUX list-commands "$name"
done

$TMUX has-session -t main || fail "the server has gone"
exit 0
