#!/bin/sh

# The name of a buffer in -b of save-buffer, show-buffer, delete-buffer,
# paste-buffer and set-buffer -n is looked up as the bytes that the user gave.
# A name that is not valid UTF-8 finds no buffer, and the error shows the name
# with its bytes as they are, as tmux 3.8 does. A buffer that has U+FFFD in its
# name is not found by the name with the bad byte.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# want COMMAND TEXT: the command must fail with the error TEXT, and TEXT has
# the bytes as they are (the output is compared as bytes).
want() {
	text=$1; shift
	want=$(printf '%s\n' "$text" | od -An -c)
	out=$("$@" 2>&1 | od -An -c)
	[ "$out" = "$want" ] || fail "$*: got '$out', want '$want'"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set-buffer -b good data || exit 1

for byte in '\200' '\351'; do
	bad=$(printf "a${byte}b")

	want "no buffer $bad" $TMUX save-buffer -b "$bad" /dev/null
	want "no buffer $bad" $TMUX show-buffer -b "$bad"
	want "unknown buffer: $bad" $TMUX delete-buffer -b "$bad"
	want "no buffer $bad" $TMUX paste-buffer -b "$bad"
	want "unknown buffer: $bad" $TMUX set-buffer -b "$bad" -n new

	# The buffer with U+FFFD in its name is another buffer: the lookup does
	# not replace the bad byte.
	$TMUX set-buffer -b "$(printf 'a\357\277\275b')" other || exit 1
	want "unknown buffer: $bad" $TMUX delete-buffer -b "$bad"
	want "no buffer $bad" $TMUX show-buffer -b "$bad"
	$TMUX delete-buffer -b "$(printf 'a\357\277\275b')" || exit 1
done

[ "$($TMUX list-buffers -F '#{buffer_name}')" = good ] || fail "a buffer changed"

$TMUX kill-server 2>/dev/null
exit 0
