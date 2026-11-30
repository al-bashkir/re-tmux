#!/bin/sh

# Numbers at the edge of the integer range in the format modifiers (found by
# oss-fuzz in C tmux): the smallest int is refused (so that negating a limit
# cannot overflow), a negative precision means the default of 6 digits, and a
# separator at the end of a modifier list is not read past.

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

# The smallest int is not a valid number here.
test_format "#{=-2147483648:@t}" "abcdef"
test_format "#{p-2147483648:@t}" "abcdef"
test_format "#{e|+|f|-2147483648:1,2}" ""

# The pad and trim widths are 10000 at most (a bigger one is not a number).
test_format "#{=-2147483647:@t}" "abcdef"
test_format "#{=10001:@t}" "abcdef"
test_format "#{=-10001:@t}" "abcdef"
test_format "#{=2:@t}" "ab"
test_format "#{=-2:@t}" "ef"
test_format "#{p-100000:@t}" "abcdef"
test_format "#{p100000:@t}" "abcdef"
test_format "#{p8:@t}" "abcdef  "
n=$($TMUX display-message -p '#{p10000:@t}' | wc -c)
[ "$n" = 10001 ] || { echo "p10000: $n bytes"; $TMUX kill-server 2>/dev/null; exit 1; }

# Precision.
test_format "#{e|+|f|3:1,2}" "3.000"
test_format "#{e|+|f|-5:1,2}" "3.000000"
test_format "#{e|+|f|-100:1,2}" "3.000000"
test_format "#{e|+|3:1,2}" "3"
# The precision is -100 to 100 at most (more digits would use all the memory).
test_format "#{e|+|f|-101:1,2}" ""
test_format "#{e|+|f|101:1,2}" ""
test_format "#{e|+|f|10000000:1,2}" ""
n=$($TMUX display-message -p '#{e|+|f|100:1,2}' | wc -c)
[ "$n" = 103 ] || { echo "precision 100: $n bytes"; $TMUX kill-server 2>/dev/null; exit 1; }

# A separator at the end of the modifiers.
test_format "#{a;}" ""
test_format "#{=3;}" ""
test_format "#{@t;}" ""

$TMUX kill-server 2>/dev/null
exit 0
