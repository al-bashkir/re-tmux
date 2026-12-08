#!/bin/sh

# An item of an array option keeps the bytes of its value, also when they are
# not valid UTF-8 (here 0x80 and 0xe9): set-option with a key, with -a, with a
# list of items and in an array of colours, where the error for a colour that
# is not right shows the bytes too. This is as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1

b80=$(printf '\200')
e9=$(printf '\351')

# is WANT COMMAND...: the command prints WANT.
is()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1) || fail "$*: failed ($(printf %s "$got" | od -c | head -3))"
	[ "$got" = "$want" ] ||
		fail "$*: got '$(printf %s "$got" | od -c | head -3)'"
}

# An item by its key, with -a, and in the same way for a string array of the
# server options.
$TMUX set -g status-format[0] "x${b80}y" || fail "set status-format[0]"
is "x${b80}y" show -gv status-format[0]
$TMUX set -ga status-format[0] "${e9}z" || fail "set -a status-format[0]"
is "x${b80}y${e9}z" show -gv status-format[0]
$TMUX set -g status-format[2] "${e9}" || fail "set status-format[2]"
is "${e9}" show -gv status-format[2]
$TMUX set -s command-alias[100] "a=${b80}" || fail "set command-alias[100]"
is "a=${b80}" show -sv command-alias[100]

# A list of items: the pieces keep their bytes.
$TMUX set -g status-format "p${e9}q" || fail "set status-format"
is "p${e9}q" show -gv status-format[0]

# A colour that is not right: the error has the bytes of the value.
out=$($TMUX set -g pane-colours[0] "x${b80}y" 2>&1)
[ "$out" = "bad colour: x${b80}y" ] ||
	fail "pane-colours: '$(printf %s "$out" | od -c | head -3)'"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
