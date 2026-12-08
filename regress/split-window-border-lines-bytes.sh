#!/bin/sh

# The error of split-window -B for a value that is not a border style shows the
# value with its bytes as they are, also when they are not valid UTF-8 (the
# client is UTF-8 capable, so the bytes go out as they are), as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# refused WANT VALUE: split-window -B must fail with the exact error, in bytes.
refused()
{
	want=$(printf '%s\n' "$1" | od -An -c)
	out=$($TMUX split-window -d -B "$2" 2>&1 | od -An -c)
	[ "$out" = "$want" ] || fail "split-window -B '$2': got '$out', want '$want'"
	if $TMUX split-window -d -B "$2" >/dev/null 2>&1; then
		fail "split-window -B '$2' did not fail"
	fi
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

refused 'pane-border-lines unknown value: xy' 'xy'
refused "$(printf 'pane-border-lines unknown value: x\377y')" "$(printf 'x\377y')"

# No pane was made.
[ "$($TMUX list-panes | wc -l)" -eq 1 ] || fail "a pane was made"

$TMUX kill-server 2>/dev/null
exit 0
