#!/bin/sh

# A character that has the most bytes it can have does not take more combining
# characters, and a combining character that does not fit is dropped and not
# written as a cell of its own (tmux afb95f3134 "Do not loop forever if the
# combining character is too long"). A letter with forty combining accents
# keeps 15 of them (31 bytes).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y5 "printf 'e'; i=0; while [ \$i -lt 40 ]; do printf '\\314\\201'; i=\$((i+1)); done; printf '\\nend'; exec sleep 100" || exit 1

i=0
while [ $i -lt 50 ]; do
	[ "$($TMUX capture-pane -p | sed -n 2p)" = "end" ] && break
	i=$((i + 1))
	sleep 0.1
done
[ "$($TMUX capture-pane -p | sed -n 2p)" = "end" ] || fail "the pane did not print the second line"

# One line: e, 15 accents of 2 bytes, newline.
bytes=$($TMUX capture-pane -p | sed -n 1p | wc -c)
[ "$bytes" = 32 ] || fail "first line has $bytes bytes, expected 32"

$TMUX kill-server 2>/dev/null
exit 0
