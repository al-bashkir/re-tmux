#!/bin/sh

# The c key in a mode clears the filter that was given with -f or typed
# with f, and all the items are shown again.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
screen() { $TMUX2 capture-pane -p; }

$TMUX new -d -x80 -y24 "cat" || exit 1
$TMUX set-buffer -b one 'ALPHA' || exit 1
$TMUX set-buffer -b two 'Beta' || exit 1
$TMUX set-buffer -b three 'gamma' || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The filter from -f shows one buffer; c clears it.
$TMUX choose-buffer -t 0 -O name -f '#{==:#{buffer_name},two}' || exit 1
sleep 0.5
screen | grep -q 'two:' || fail "filter: two not shown"
screen | grep -q 'one:' && fail "filter: one shown"
$TMUX2 send-keys c
sleep 0.5
for b in one two three; do
	screen | grep -q "$b:" || fail "after c: $b not shown"
done
$TMUX2 send-keys q
sleep 0.3

# A filter typed with f is cleared too, and c with no filter is harmless.
$TMUX choose-buffer -t 0 -O name || exit 1
sleep 0.5
$TMUX2 send-keys f
$TMUX2 send-keys -l '#{==:#{buffer_name},one}'
$TMUX2 send-keys Enter
sleep 0.5
screen | grep -q 'two:' && fail "typed filter: two shown"
$TMUX2 send-keys c
sleep 0.5
for b in one two three; do
	screen | grep -q "$b:" || fail "after typed filter and c: $b not shown"
done
$TMUX2 send-keys c
sleep 0.3
screen | grep -q 'one:' || fail "second c: one not shown"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
