#!/bin/sh

# set-environment and show-environment in a server with no session: without
# -g the error is "no current session" (also with -F, -u and -r); with -g the
# global environment is used.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

$TMUX start-server \; set-option -s exit-empty off || fail "start-server failed"
[ -z "$($TMUX list-sessions -F x 2>/dev/null)" ] || fail "the server has a session"

want "set" "$(err set-environment A b)" "no current session"
want "set -F" "$(err set-environment -F A '#{session_name}')" "no current session"
want "set -u" "$(err set-environment -u A)" "no current session"
want "set -r" "$(err set-environment -r A)" "no current session"
want "show" "$(err show-environment)" "no current session"
want "show -s" "$(err show-environment -s A)" "no current session"
want "set -t" "$(err set-environment -t nosuch A b)" "no such session: nosuch"
want "show -t" "$(err show-environment -t nosuch A)" "no such session: nosuch"

# The global environment needs no session.
$TMUX set-environment -g E11_A one || fail "set-environment -g failed"
want "-g" "$($TMUX show-environment -g E11_A)" "E11_A=one"
$TMUX set-environment -g -F E11_B '#{session_name}-x' || fail "set-environment -g -F failed"
want "-g -F" "$($TMUX show-environment -g E11_B)" "E11_B=-x"
$TMUX set-environment -g -r E11_A || fail "set-environment -g -r failed"
want "-g -r" "$($TMUX show-environment -g E11_A)" "-E11_A"
$TMUX set-environment -g -u E11_A || fail "set-environment -g -u failed"
want "-g -u" "$(err show-environment -g E11_A)" "unknown variable: E11_A"

exit 0
