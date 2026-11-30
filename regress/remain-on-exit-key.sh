#!/bin/sh

# remain-on-exit key keeps a pane that has exited until a key is pressed in
# it (a mouse key does not count), then the pane goes away.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g remain-on-exit key || fail "remain-on-exit key refused"
[ "$($TMUX show -gv remain-on-exit)" = "key" ] || fail "value: $($TMUX show -gv remain-on-exit)"
$TMUX set -g remain-on-exit sometimes 2>/dev/null && fail "bad value accepted"
$TMUX split-window -d 'exit 3' || exit 1
sleep 1
[ "$($TMUX list-panes -F '#{pane_dead}' | paste -sd,)" = "0,1" ] || fail "dead pane: $($TMUX list-panes -F '#{pane_dead}' | paste -sd,)"

# The tty of the dead pane may be the tty of the outer pane (it is reused), so
# unset TMUX to attach without the nesting check.
$TMUX2 new -d -x40 -y10 "env -u TMUX TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX select-pane -t :.1 || exit 1

# A mouse key in the dead pane (rows 6 to 9) does not remove it.
$TMUX set -g mouse on || exit 1
$TMUX2 send-keys -l "$(printf '\033[<0;5;8M\033[<0;5;8m')"
sleep 1
[ "$($TMUX list-panes | wc -l)" -eq 2 ] || fail "removed by the mouse"
[ "$($TMUX display -p -t :.1 '#{pane_active}')" = 1 ] || fail "the click did not go to the dead pane"

# A key does.
$TMUX2 send-keys x
sleep 1
[ "$($TMUX list-panes | wc -l)" -eq 1 ] || fail "not removed by a key: $($TMUX list-panes | wc -l) panes"
[ "$($TMUX list-panes -F '#{pane_dead}')" = "0" ] || fail "wrong pane left"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
