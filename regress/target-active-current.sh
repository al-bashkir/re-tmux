#!/bin/sh

# The target @ (also {active} and {current}) is the window and the active pane
# of the current client. Without a client it is an error.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 -n one cat || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d cat || exit 1
$TMUX new-window -d -n two cat || exit 1
for t in @ '{active}' '{current}'; do
	$TMUX display -p -t "$t" x >/dev/null 2>&1 && fail "$t without a client"
done

# The default mouse key that swaps a window with a Ctrl click uses it. (The
# one for the pane, C-MouseDown1Pane, is replaced in a later tmux version.)
$TMUX list-keys -T root C-MouseDown1Status | grep -q 'swap-window.*-t *@' || fail "C-MouseDown1Status: $($TMUX list-keys -T root C-MouseDown1Status)"

$TMUX bind -n F4 'swap-pane -d -s@ -t one.0' || exit 1
$TMUX bind -n F5 'rename-window -t@ renamed' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# swap-pane -s@: the active pane of the window of the client (index 1) swaps
# with pane 0.
$TMUX select-window -t one
$TMUX select-pane -t one.1
before=$($TMUX list-panes -t one -F '#{pane_id}' | tr '\n' ' ')
$TMUX2 send-keys F4
sleep 1
after=$($TMUX list-panes -t one -F '#{pane_id}' | tr '\n' ' ')
[ "$before" != "$after" ] || fail "swap-pane -s@ did nothing: $before"

# rename-window -t@: the window of the client.
$TMUX select-window -t two
$TMUX2 send-keys F5
sleep 1
[ "$($TMUX display -p -t:2 '#{window_name}')" = renamed ] || fail "rename-window -t@: $($TMUX list-windows -F '#{window_name}' | tr '\n' ' ')"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
