#!/bin/sh

# The value of a terminal-overrides entry has its vis(3) escapes decoded: octal
# (one to three digits), \E, \s, \n, the meta forms \M-x and \M^x, the control
# forms \^x, and a backslash before $ that gives no byte. A value that does not
# decode (\q) is kept as it was written. show-messages -T shows each value
# with its bytes escaped again.

PATH=/bin:/usr/bin:$PATH
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s s -x 80 -y 24 'exec sleep 100' || fail "new-session failed"
$TMUX2 new-session -d -s o -x 80 -y 24 'exec sleep 100' || fail "outer new-session failed"

set_cap()
{
	$TMUX set -as terminal-overrides "screen*:$1=$2" || fail "set $1"
}

# Three octal digits, then a digit after them; two digits then a letter.
set_cap Ss 'a\033b\0012'
set_cap Se '\E[0m\s\12x'
# One digit at the end of the value; the value of a full escape wraps.
set_cap Cs 'p\1'
set_cap Cr 'q\777'
# Meta and control forms.
set_cap Setulc '\M-d\M^Z\^Z\^?'
# A backslash before $ gives no byte; \\ is one backslash.
set_cap Sync 'a\$b\\c'
# A value that does not decode is kept as it was written.
set_cap Smulx '\qz'

$TMUX2 new-window -d -n w "env TERM=screen $TMUX attach-session -t s" ||
	fail "outer window failed"
n=0
until [ "$($TMUX list-clients -F x 2>/dev/null)" = x ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

msgs=$($TMUX show-messages -T) || fail "show-messages failed"

check()
{
	echo "$msgs" | grep -aF " $1: (string) $2" >/dev/null ||
		fail "$1 is not $2: $(echo "$msgs" | grep -a " $1:" | od -c | head -4)"
}

check Ss 'a\033b\0012'
check Se '\033[0m \nx'
check Cs 'p\001'
check Cr 'q\377'
check Setulc '\344\232\032\177'
check Sync 'ab\\c'
check Smulx '\\qz'

$TMUX detach-client -s s 2>/dev/null
stop_server $TMUX || fail "the server does not stop"
exit 0
