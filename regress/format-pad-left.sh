#!/bin/sh

# A negative width in the p modifier pads on the left so the text is as wide
# as the width; the padding is not wider than that.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"

# test_format $format $expected_result
test_format()
{
	out=$($TMUX display-message -p "$1")
	if [ "$out" != "$2" ]; then
		echo "Format test failed for '$1'."
		echo "Expected: '$2'"
		echo "But got   '$out'"
		$TMUX kill-server 2>/dev/null
		exit 1
	fi
}

$TMUX kill-server 2>/dev/null
$TMUX new-session -d || exit 1
$TMUX set @t abcdef || exit 1

test_format "#{p-8:@t}" "  abcdef"
test_format "#{p-7:@t}" " abcdef"
test_format "#{p-6:@t}" "abcdef"
test_format "#{p-3:@t}" "abcdef"
test_format "#{p8:@t}" "abcdef  "
test_format "#{p-12:@t}" "      abcdef"

$TMUX kill-server 2>/dev/null
exit 0
