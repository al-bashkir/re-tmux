#!/bin/sh

# In copy mode, the word under the cursor (copy_cursor_word) goes over the
# second cell of a wide character, backwards and forwards.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# "ab", a wide character (columns 2 and 3), "cd", a space and "ef".
LC_ALL=C.UTF-8 $TMUX new -d -x40 -y5 "printf 'ab\\344\\270\\255cd ef\\n'; cat" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
$TMUX send-keys -X start-of-line || exit 1
# From each of the five characters of the word.
for n in 0 1 2 3 4; do
	$TMUX send-keys -X start-of-line || exit 1
	[ "$n" = 0 ] || $TMUX send-keys -X -N $n cursor-right || exit 1
	w=$($TMUX display -p '#{copy_cursor_word}')
	[ "$w" = "ab中cd" ] || fail "character $n: $w"
done

$TMUX kill-server 2>/dev/null
exit 0
