#!/bin/sh

# In copy mode, the word under the cursor (copy_cursor_word, mouse_word)
# continues over a wrapped line, also when the copy mode screen is scrolled.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# One word of 26 characters in a pane of 20 columns: it wraps. Then enough
# lines to push it into the history.
$TMUX new -d -x20 -y5 "printf 'abcdefghijklmnopqrstuvwxyz\\n'; seq 1 10; cat" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
$TMUX send-keys -X start-of-line || exit 1
w=$($TMUX display -p '#{copy_cursor_word}')
[ "$w" = "abcdefghijklmnopqrstuvwxyz" ] || fail "first line: $w"
$TMUX send-keys -X cursor-down || exit 1
$TMUX send-keys -X start-of-line || exit 1
w=$($TMUX display -p '#{copy_cursor_word}')
[ "$w" = "abcdefghijklmnopqrstuvwxyz" ] || fail "second line: $w"

$TMUX kill-server 2>/dev/null
exit 0
