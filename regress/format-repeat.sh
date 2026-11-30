#!/bin/sh

# The R modifier repeats its first argument as many times as the second one
# says (1 to 10000); a bad count gives an empty string.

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
$TMUX set @n 3 || exit 1
$TMUX set @s ab || exit 1

test_format "#{R:ab,1}" "ab"
test_format "#{R:ab,3}" "ababab"
test_format "#{R:-,10}" "----------"
test_format "#{R:#{@s},#{@n}}" "ababab"
test_format "#{R:x,0}" ""
test_format "#{R:x,-1}" ""
test_format "#{R:x,abc}" ""
test_format "#{R:x,10001}" ""
test_format "#{R:x,}" ""
test_format "a#{R:xy,2}b" "axyxyb"

# Ten thousand times a character.
n=$($TMUX display-message -p '#{R:x,10000}' | wc -c)
[ "$n" = 10001 ] || { echo "10000 times: $n bytes"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
