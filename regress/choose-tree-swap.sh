#!/bin/sh

# In choose-tree, J and S-Down swap the window under the cursor with the next
# window of the session, K and S-Up with the previous one. The cursor and the
# current window follow the swapped window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Window names in the order of the indexes, and the current one.
names() { $TMUX list-windows -F '#{window_name}#{?window_active,*,}' | tr '\n' ' '; }
# Send a key to the tree, through the outer terminal.
key() { $TMUX2 send-keys "$1"; sleep 0.5; }

$TMUX new -d -x80 -y24 -n a cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -n b cat || exit 1
$TMUX neww -d -n c cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

[ "$(names)" = "a* b c " ] || fail "start: $(names)"
$TMUX choose-tree -w -N || exit 1
sleep 1

key J
[ "$(names)" = "b a* c " ] || fail "J: $(names)"
key S-Down
[ "$(names)" = "b c a* " ] || fail "S-Down: $(names)"
# At the last window nothing happens.
key J
[ "$(names)" = "b c a* " ] || fail "J at the end: $(names)"
key K
[ "$(names)" = "b a* c " ] || fail "K: $(names)"
key S-Up
[ "$(names)" = "a* b c " ] || fail "S-Up: $(names)"
key K
[ "$(names)" = "a* b c " ] || fail "K at the start: $(names)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
