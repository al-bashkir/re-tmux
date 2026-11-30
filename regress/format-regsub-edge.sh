#!/bin/sh

# The s modifier with an empty regular expression returns the text as it is
# (the regular expression library would match an empty string everywhere).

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

test_format "#{s/b/X/:@t}" "aXc"
test_format "#{s//X/:@t}" "abc"
test_format "#{s///:@t}" "abc"
test_format "#{s/b/X/:}" ""

# A backslash at the end of the replacement does not read past the end of it.
test_format "#{s/b/X\\:@t}" 'aX\c'
test_format "#{s/b/\\:@t}" 'a\c'
test_format "#{s/b/\\1\\:@t}" 'a1\c'
test_format "#{s/(b)/[\\1]:@t}" "a[b]c"

$TMUX kill-server 2>/dev/null
exit 0
