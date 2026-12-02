#!/bin/sh

# No mode uses mouse motion events, so a pane in a mode drops them instead of
# redrawing on every movement (tmux 973c4ab569). The client of the inner server
# gets no output for mouse moves over a tree mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x70 -y20 -s main cat || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x70 -y20 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1
$TMUX choose-tree -w -t main:0.0 || exit 1
sleep 1

client=$($TMUX list-clients -F '#{client_name}')
before=$($TMUX display -p -c "$client" '#{client_written}')
# Mouse motion with no button (SGR, button code 35) at 20 positions.
i=0
while [ $i -lt 20 ]; do
	$TMUX2 send-keys -l "$(printf '\033[<35;%d;5M' $((10 + i)))"
	i=$((i + 1))
done
sleep 1
after=$($TMUX display -p -c "$client" '#{client_written}')
[ "$after" = "$before" ] || fail "mouse moves redrew the mode: $before -> $after bytes written"

# The mode still works.
$TMUX send-keys -t main:0.0 q
sleep 1
$TMUX list-panes -F '#{pane_in_mode}' | grep -q 0 || fail "mode did not close"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
