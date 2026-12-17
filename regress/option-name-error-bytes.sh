#!/bin/sh

# The errors of set-option and show-options for an option name or a target
# show their text byte for byte, also when it has bytes that are not valid
# UTF-8 (here 0x80): an option that does not exist, a name that is not an
# array, an option that is already set, and a session, a window or a pane
# that does not exist. This is as in tmux 3.8.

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

err "invalid option: $bad" set -g "$bad" x
err "invalid option: $bad" show -g "$bad"
err "invalid option: $bad" show -gv "$bad"
err "invalid option: $bad" show -w "$bad"
err "invalid option: @$bad" show -g "@$bad"
err "not an array: @$bad[1]" set -g "@$bad[1]" 1
err "not an array: mouse[1]" set -g mouse[1] "$bad"
$TMUX set -g "@$bad" 1 || fail "set @bad"
err "already set: @$bad" set -go "@$bad" 2

err "no such session: $bad" set -t "$bad" status on
err "no such session: $bad" show -t "$bad"
err "no such session: $bad" show -t "$bad" status
err "no such pane: $bad" set -p -t "$bad" window-style fg=red
err "no such pane: $bad" show -p -t "$bad"
err "no such window: $bad" set -w -t "$bad" automatic-rename off
err "no such window: $bad" set -t "$bad" window-style fg=red
err "no such window: $bad" show -w -t "$bad"
err "no such window: $bad" showw -t "$bad" automatic-rename

# With -q there is no error.
[ -z "$($TMUX set -gq "$bad" x 2>&1)" ] || fail "set -q"
[ -z "$($TMUX set -q -t "$bad" status on 2>&1)" ] || fail "set -q -t"
[ -z "$($TMUX show -q -t "$bad" 2>&1)" ] || fail "show -q -t"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
