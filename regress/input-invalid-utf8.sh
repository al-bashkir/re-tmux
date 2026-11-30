#!/bin/sh

# Invalid UTF-8 in the output of a program is replaced by U+FFFD, one for each
# invalid sequence, instead of being dropped.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

R=$(printf '\357\277\275')

# probe text wanted-line
probe() {
	LC_ALL=C.UTF-8 $TMUX new -d -x20 -y5 "printf '$1'; cat" || exit 1
	sleep 0.4
	line=$($TMUX capturep -p | head -1)
	$TMUX kill-server 2>/dev/null
	sleep 0.2
	[ "$line" = "$2" ] || fail "$1: got '$line', wanted '$2'"
}

# A byte that cannot start a sequence.
probe 'a\377b' "a${R}b"
# A continuation byte alone.
probe 'a\200b' "a${R}b"
# A start byte, then ASCII.
probe 'a\303b' "a${R}b"
# A start byte, then another start byte (one replacement).
probe 'a\303\303b' "a${R}b"
# A sequence which is cut short, then ASCII, and an overlong one.
probe 'a\342\202b' "a${R}b"
probe 'a\340\200\200b' "a${R}b"
# A start byte before a C0 control character (here, a line feed).
probe 'a\303\nb' "a${R}"
# Valid UTF-8 is not touched.
probe 'a\303\251b' "a$(printf '\303\251')b"

exit 0
