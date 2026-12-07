#!/bin/sh

# The error of set-option for a value that does not fit the type of the option
# (a flag, a number, a key, a colour, a choice, a pattern, a shell) shows the
# value byte for byte, also when it has bytes that are not valid UTF-8 (here
# 0xff and 0x80), as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

$TMUX new -d -x60 -y12 'sleep 100' || exit 1

ff=$(printf '\377')
b80=$(printf '\200')

# check OPTION TEXT: set-option of the option to the bad values gives TEXT and
# the value.
check()
{
	option=$1
	text=$2
	for v in "x${ff}y" "${b80}" "a${ff}b${b80}"; do
		out=$($TMUX set -g "$option" "$v" 2>&1)
		[ "$out" = "$text: $v" ] ||
			fail "$option: '$(printf %s "$out" | od -c | head -3)'"
	done
}

check mouse 'bad value'
check history-limit 'value is invalid'
check prefix 'bad key'
check status-fg 'bad colour'
check status-position 'unknown value'
check default-shell 'not a suitable shell'
check default-size 'value is invalid'
check status-style 'invalid style'
check cursor-colour 'invalid colour'

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
rm -rf "$OUT"
exit 0
