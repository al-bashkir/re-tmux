#!/bin/sh

# The command of a hook keeps the bytes of its text, also when they are not
# valid UTF-8 (here 0x80 and 0xe9): set-hook for a hook and for a user hook,
# show-hooks, the error for a command that does not exist, and a user hook that
# runs. This is as in tmux 3.8. (The byte 0xff is not used: tmux 3.8 takes it
# as the end of a command string.)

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

# A hook is an array of commands: the text is parsed when it is set, and show-hooks
# prints the command with the bytes that are not UTF-8 as octal escapes.
$TMUX set-hook -g window-linked "display-message -p x${b80}y" || fail "set-hook"
is 'window-linked[0] display-message -p x\200y' show-hooks -g window-linked
$TMUX set-hook -ga window-linked "display-message -p ${e9}z" || fail "set-hook -a"
is 'window-linked[0] display-message -p x\200y
window-linked[1] display-message -p \351z' show-hooks -g window-linked
$TMUX set-hook -g window-linked[3] "display-message -p ${e9}${b80}" || fail "set-hook [3]"
is 'window-linked[3] display-message -p \351\200' show-hooks -g 'window-linked[3]'

# A command that does not exist: the error has the bytes of its name.
out=$($TMUX set-hook -g window-unlinked "x${b80}y" 2>&1)
[ "$out" = "unknown command: x${b80}y" ] ||
	fail "unknown command: '$(printf %s "$out" | od -c | head -3)'"

# A user hook is a string: it is parsed when it runs.
$TMUX set-hook -g @h "set -g @got x${b80}y${e9}" || fail "set-hook @h"
$TMUX set-hook -R @h || fail "set-hook -R"
is "x${b80}y${e9}" show -gv @got

# A subscription (set-hook -B) keeps the bytes of its command, also with -a.
$TMUX set-hook -g -B '@mon::#{session_name}' "display-message x${b80}y" ||
	fail "set-hook -B"
$TMUX set-hook -ga -B '@mon::#{session_name}' " ${e9}z" || fail "set-hook -aB"
is "display-message x${b80}y ${e9}z" show -gv @mon

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
