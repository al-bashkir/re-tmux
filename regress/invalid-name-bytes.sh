#!/bin/sh

# A session or window name that is not valid UTF-8 is refused, and the error
# shows the name with its bytes as they are, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# refused WHAT COMMAND...: the command must fail with the exact error.
refused() {
	what=$1; shift
	want=$(printf 'invalid %s name: a\377b\n' "$what" | od -An -c)
	out=$("$@" 2>&1 | od -An -c)
	[ "$out" = "$want" ] || fail "$*: got '$out', want '$want'"
}

bad=$(printf 'a\377b')

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX splitw -d 'sleep 100' || exit 1

refused window $TMUX break-pane -d -n "$bad" -s :.1
[ "$($TMUX list-windows | wc -l)" = 1 ] || fail "break-pane made a window"

$TMUX kill-server 2>/dev/null
exit 0
