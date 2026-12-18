#!/bin/sh

. ./regress-common.inc

# swap-window gives each winlink the window of the other one. Each window keeps
# the number of winlinks that show it, so after a swap the window that a winlink
# shows is the one that goes away with it, and the other window stays. Three
# cases: kill-window in one session, kill-session after a swap between two
# sessions, and kill-window after a swap in choose-tree.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
stop_server $TMUX2
stop_server $TMUX

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Index and name of the windows of a session.
wins() { $TMUX list-windows -t "$1" -F '#{window_index}:#{window_name}#{?window_active,*,}' | tr '\n' ' '; }
# Send a key to the tree, through the outer terminal.
key() { $TMUX2 send-keys "$1"; sleep 0.5; }

# Case 1: swap two windows of a session, then kill the one at index 0.
$TMUX new -d -x80 -y24 -s one -n a 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -t one -n b 'sleep 100' || fail "new-window b"
[ "$(wins one)" = "0:a* 1:b " ] || fail "start: $(wins one)"
$TMUX swap-window -d -s one:0 -t one:1 || fail "swap-window"
[ "$(wins one)" = "0:b 1:a* " ] || fail "after swap-window: $(wins one)"
$TMUX kill-window -t one:0 || fail "kill-window"
[ "$(wins one)" = "1:a* " ] || fail "after kill-window: $(wins one)"
[ "$($TMUX display -p -t one:1 '#{window_name} #{window_panes} #{window_linked}')" = "a 1 0" ] ||
	fail "window a: $($TMUX display -p -t one:1 '#{window_name} #{window_panes} #{window_linked}')"

# Case 2: swap between two sessions, then kill the first session.
$TMUX new -d -s two -n c 'sleep 100' || fail "new-session two"
$TMUX swap-window -s one:1 -t two:0 || fail "swap-window between sessions"
[ "$(wins one)" = "1:c* " ] || fail "session one after swap: $(wins one)"
[ "$(wins two)" = "0:a* " ] || fail "session two after swap: $(wins two)"
$TMUX kill-session -t one || fail "kill-session"
[ "$(wins two)" = "0:a* " ] || fail "session two after kill-session: $(wins two)"
[ "$($TMUX list-windows -a -F '#{window_name}' | tr '\n' ' ')" = "a " ] ||
	fail "all windows: $($TMUX list-windows -a -F '#{window_name}' | tr '\n' ' ')"
stop_server $TMUX

# Case 3: swap in choose-tree, then kill the window at index 0.
$TMUX new -d -x80 -y24 -s x -n a cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -n b cat || exit 1
$TMUX neww -d -n c cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1
[ "$(wins x)" = "0:a* 1:b 2:c " ] || fail "tree, start: $(wins x)"
$TMUX choose-tree -w -N || exit 1
sleep 1
key J
[ "$(wins x)" = "0:b 1:a* 2:c " ] || fail "tree, J: $(wins x)"
$TMUX kill-window -t x:0 || fail "tree, kill-window"
[ "$(wins x)" = "1:a* 2:c " ] || fail "tree, after kill-window: $(wins x)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
