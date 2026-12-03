#!/bin/sh

# The q modifier puts a backslash before the characters that the shell treats
# as special, which includes a newline and a tab (tmux d57d75deee "Include \n
# and \t in shell special characters"). A tab comes back as it was; a newline
# after a backslash is a line continuation, so the shell joins the two lines. It
# also covers { and } (tmux 402d366bba "Add {} to shell escape characters"), which
# the shell uses for brace expansion.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp -d) || exit 1
trap 'rm -rf "$TMP"; $TMUX kill-server 2>/dev/null' 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

# check VALUE EXPECTED: what the shell makes of "printf %s #{q:@v}".
check() {
	$TMUX set -g @v "$1" || fail "set"
	rm -f "$TMP/out"
	$TMUX run-shell "printf %s #{q:@v} >'$TMP/out'" || fail "run-shell"
	got=$(cat "$TMP/out"; echo x)
	[ "$got" = "$2x" ] || fail "value '$1' came back as '${got%x}', expected '$2'"
}

check 'a b' 'a b'
check 'a;b' 'a;b'
check "$(printf 'a\tb')" "$(printf 'a\tb')"
check "$(printf '\t\t')" "$(printf '\t\t')"
check "a
b" "ab"
check "$(printf 'x\ty\nz')" "$(printf 'x\tyz')"
check '{a,b}' '{a,b}'
check 'a{b}c' 'a{b}c'

exit 0
