#!/bin/sh

# The errors of set-environment and show-environment show the session name or
# the variable name byte for byte, also when it has bytes that are not valid
# UTF-8 (here 0x80), as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1

bad=$(printf 'x\200y')

# err WANT COMMAND...: the command fails and says WANT.
err()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1) && fail "$*: no error"
	[ "$got" = "$want" ] ||
		fail "$*: got '$(printf %s "$got" | od -c | head -3)'"
}

err "no such session: $bad" set-environment -t "$bad" A b
err "no such session: $bad" show-environment -t "$bad"
err "no such session: $bad" show-environment -t "$bad" A
err "unknown variable: $bad" show-environment -g "$bad"
err "unknown variable: $bad" show-environment "$bad"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
