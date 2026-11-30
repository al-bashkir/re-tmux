#!/bin/sh

# In the s modifier, \1 to \9 in the replacement are the matched groups; the
# digit is not copied as well.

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
$TMUX set @t abc || exit 1

test_format "#{s/(b)/[\\1]:@t}" "a[b]c"
test_format "#{s/(a)(b)/\\2\\1:@t}" "bac"
test_format "#{s/b/\\0\\0:@t}" "abbc"
test_format "#{s/b/<\\5>:@t}" "a<5>c"

$TMUX kill-server 2>/dev/null
exit 0
