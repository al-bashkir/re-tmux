#!/bin/sh

# The error of select-layout for a layout string that is wrong shows the string
# with its bytes as they are, also when they are not valid UTF-8 (the client
# is UTF-8 capable, so the bytes go out as they are), as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# refused WANT LAYOUT: select-layout must fail with the exact error, in bytes.
refused() {
	want=$(printf '%s\n' "$1" | od -An -c)
	out=$($TMUX select-layout "$2" 2>&1 | od -An -c)
	[ "$out" = "$want" ] || fail "select-layout '$2': got '$out', want '$want'"
	if $TMUX select-layout "$2" >/dev/null 2>&1; then
		fail "select-layout '$2' did not fail"
	fi
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX splitw -d 'sleep 100' || exit 1
before=$($TMUX display -p '#{window_layout}')

# A string with ASCII only, for the text of the error.
refused 'malformed layout header: xy' 'xy'
# A byte that is not UTF-8 in the middle of the string.
refused "$(printf 'malformed layout header: x\377y')" "$(printf 'x\377y')"
# A good header with a body that has such a byte (the checksum is wrong).
refused "$(printf 'invalid layout checksum: 0000,80x24,0,0\377y')" "$(printf '0000,80x24,0,0\377y')"

# The layout did not change.
[ "$($TMUX display -p '#{window_layout}')" = "$before" ] || fail "the layout changed"

$TMUX kill-server 2>/dev/null
exit 0
