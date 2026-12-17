#!/bin/sh

# confirm-before: the prompt asks one key. y runs the command; -c names
# another key (and then y does not run it); Enter runs it only with -y; any
# other key, Escape, C-c and C-g do not run it; a capital letter is not the
# same key. -p sets the text of the prompt (the default names the command,
# with the key and n). A confirm key that is not one character, a bad
# command, a bad client and a wrong argument give the error of the command.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# prompt TEXT: wait (at most 5 s) until the outer screen shows (or, with
# SHOWN=no, does not show) the text.
prompt()
{
	n=0
	while :; do
		if $TMUX2 capture-pane -p | grep -qF "$1"; then
			[ "${SHOWN:-yes}" = yes ] && return 0
		else
			[ "${SHOWN:-yes}" = no ] && return 0
		fi
		n=$((n + 1))
		[ $n -le 50 ] || fail "prompt '$1': shown is not ${SHOWN:-yes}: $($TMUX2 capture-pane -p | grep -v '^$' | tail -n 2)"
		sleep 0.1
	done
}

# try WANT KEY ARGS...: confirm-before with the arguments and a command that
# sets @r to the name; the key is typed, and @r is WANT (the name or empty).
# The prompt is the default one, with the text in P if it is set.
try()
{
	want=$1
	key=$2
	shift 2
	$TMUX set -gu @r || fail "set -u failed"
	$TMUX confirm-before -b "$@" "set -g @r ran" || fail "confirm-before $* failed"
	SHOWN=yes prompt "${P:-Confirm 'set-option'? (y/n)}"
	$TMUX2 send-keys "$key" || fail "send-keys failed"
	SHOWN=no prompt "${P:-Confirm 'set-option'?}"
	# The command runs when the prompt has gone: wait for it (or, if it must
	# not run, give the server a few more round trips).
	n=0
	while :; do
		got=$($TMUX show-options -gqv @r)
		[ "$got" = "$want" ] && [ -n "$want" ] && break
		n=$((n + 1))
		[ $n -le 50 ] || break
		[ -z "$want" ] && [ $n -ge 3 ] && break
		sleep 0.1
	done
	[ "$got" = "$want" ] || fail "confirm-before $* with $key: @r is '$got', want '$want'"
}

$TMUX new-session -d -s s -x 80 -y 24 cat || fail "new-session failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# The key y; nothing else runs the command, also not a capital Y and Enter.
try ran y
try "" Y
try "" n
try "" x
try "" Enter
try "" Escape
try "" C-c
try "" C-g

# -y: Enter runs the command too, n still does not.
try ran Enter -y
try ran y -y
try "" n -y
try "" Escape -y

# -c: the key is c (the prompt shows it), and y, C and Enter do not run it.
P="Confirm 'set-option'? (c/n)"
try ran c -c c
try "" y -c c
try "" C -c c
try "" Enter -c c
try ran Enter -c c -y
P=

# -p: the text of the prompt is the text (the key is not shown).
P="Really do it?"
try ran y -p "Really do it?"
try ran c -p "Really do it?" -c c
try "" y -p "Really do it?" -c c
P=

# Errors.
want "key" "$(err confirm-before -c cc 'display x')" "invalid confirm key"
want "empty key" "$(err confirm-before -c '' 'display x')" "invalid confirm key"
want "no command" "$(err confirm-before)" "command confirm-before: too few arguments (need at least 1)"
want "arguments" "$(err confirm-before a b)" "command confirm-before: too many arguments (need at most 1)"
want "flag" "$(err confirm-before -x y)" "command confirm-before: unknown flag -x"
want "-c value" "$(err confirm-before -c)" "command confirm-before: -c expects an argument"
want "-p value" "$(err confirm-before -p)" "command confirm-before: -p expects an argument"
want "bad command" "$(err confirm-before 'bad command here')" "unknown command: bad"
want "bad client" "$(err confirm-before -t nosuch 'display x')" "can't find client: nosuch"

exit 0
