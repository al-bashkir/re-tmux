#!/bin/sh

# When the server cannot run the job (fork fails because the process limit is
# reached), run-shell and if-shell report "failed to run command: X" with the
# command as it is, also when it has bytes that are not valid UTF-8, as in tmux
# 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v prlimit >/dev/null 2>&1 || { echo "no prlimit, skipped"; exit 0; }

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap "rm -rf $DIR; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX new -d -x20 -y5 cat || fail "new"
pid=$($TMUX display -p '#{pid}')
# A user without the privilege to pass the limit cannot fork any more.
prlimit --pid "$pid" --nproc=1: || { echo "prlimit failed, skipped"; exit 0; }

# check WANT COMMAND...: the output of the command is WANT and a newline.
check() {
	want=$1
	shift
	timeout 10 "$@" >"$DIR/out" 2>&1
	printf '%s\n' "$want" >"$DIR/want"
	cmp -s "$DIR/out" "$DIR/want" || fail "$*: got $(od -c <"$DIR/out" | head -3)"
}

for bad in "$(printf 'x\200y')" "$(printf 'x\351y')"; do
	check "failed to run command: true # $bad" $TMUX run-shell "true # $bad"
	check "failed to run command: true # $bad" $TMUX if-shell "true # $bad" "display-message -p yes"
done

# The server is still there.
[ "$($TMUX display -p ok)" = ok ] || fail "server"
exit 0
