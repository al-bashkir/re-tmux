#!/bin/sh

# A pane can print a character that tmux 3.8 keeps in its grid but that is not
# valid UTF-8: the bytes f4 90 80 80 (U+110000). The formats copy_cursor_line
# and copy_cursor_word give its bytes as they are, and the server does not
# exit.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y5 "printf 'a\\364\\220\\200\\200b\\n'; sleep 100" || exit 1
n=0
while ! $TMUX capture-pane -p | grep -q b; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no output of the pane"
	sleep 0.1
done

want=$(printf 'a\364\220\200\200b')
$TMUX copy-mode || fail "copy-mode"
$TMUX send-keys -X top-line || fail "top-line"
$TMUX send-keys -X start-of-line || fail "start-of-line"
for f in copy_cursor_line copy_cursor_word; do
	got=$($TMUX display -p "#{$f}" 2>&1)
	[ "$got" = "$want" ] || fail "$f: '$(printf %s "$got" | od -c | head -2)'"
done
$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"

$TMUX kill-server 2>/dev/null
exit 0
