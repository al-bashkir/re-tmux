#!/bin/sh

# The title stack (CSI 22;2 t push, CSI 23;2 t pop) keeps at most 10 titles (the
# oldest is dropped) and gives a title back as it was pushed, not cleaned a
# second time.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
title() { $TMUX display -p '#{pane_title}'; }
# The pane prints each line it gets (with the escapes made real) as its output.
$TMUX respawn-pane -k 'while IFS= read -r l; do printf "%b" "$l"; done' || exit 1
sleep 0.5
line() { $TMUX send-keys -l "$1"; $TMUX send-keys Enter; sleep 0.3; }

# A backslash is escaped in a title; push and pop must not escape it again.
line '\033]2;a\\\\b\007'
before=$(title)
[ -n "$before" ] || fail "no title"
line '\033[22;2t'
line '\033]2;zz\007'
[ "$(title)" = zz ] || fail "title not changed: $(title)"
line '\033[23;2t'
[ "$(title)" = "$before" ] || fail "title after pop: $(title), before push: $before"

# Eleven pushes keep ten: the first one is lost.
i=1
while [ $i -le 11 ]; do
	line "\\033]2;t$i\\007"
	line '\033[22;2t'
	i=$((i + 1))
done
line '\033]2;now\007'
i=1
while [ $i -le 10 ]; do
	line '\033[23;2t'
	i=$((i + 1))
done
[ "$(title)" = t2 ] || fail "after ten pops: $(title)"
line '\033[23;2t'
[ "$(title)" = t2 ] || fail "after eleven pops: $(title)"

$TMUX kill-server 2>/dev/null
exit 0
