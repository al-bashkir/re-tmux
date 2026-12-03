#!/bin/sh

# The #? conditional takes pairs of a condition and a value (else if), and then
# an optional value for when no condition is true. With no such value, it is
# the empty string.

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
$TMUX set @true 1 || exit 1
$TMUX set @false 0 || exit 1
$TMUX set @warm Summer || exit 1
$TMUX set @cold Winter || exit 1

# No value: a true condition gives "", a false one too.
test_format "#{?}" ""
test_format "#{?abc}" "abc"
test_format "#{?@true,abc}" "abc"
test_format "#{?@false,abc}" ""

# Else if.
test_format "#{?@true,abc,@true,xyz}" "abc"
test_format "#{?@false,abc,@true,xyz}" "xyz"
test_format "#{?@false,abc,@false,xyz}" ""
test_format "#{?@false,abc,@false,xyz,default}" "default"
test_format "#{?@false,a,@false,b,@true,c,d}" "c"

# Expansion in the conditions and the values.
test_format "#{?#{@warm}}" "Summer"
test_format "#{?#{@true},#{@warm}}" "Summer"
test_format "#{?#{@false},#{@warm},#{@cold}}" "Winter"
test_format "#{?#{@false},#{@warm},#{@false},x,#{@cold}}" "Winter"

$TMUX kill-server 2>/dev/null
exit 0
