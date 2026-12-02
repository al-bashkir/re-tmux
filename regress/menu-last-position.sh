#!/bin/sh

# tmux 76b693aa81 "Add C-b g , and C-b g . for move and resize menus":
# display-menu -x L -y L opens the menu where the previous menu was, and the
# key table "move" has the keys , . and 0.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1

# The keys of the table "move" and the menus of the pane menu.
keys=$($TMUX list-keys -T move)
echo "$keys" | grep -q -- '-T move  *, .*display-menu' || fail "no binding for ,"
echo "$keys" | grep -q -- '-T move  *\. .*display-menu' || fail "no binding for ."
echo "$keys" | grep -q -- '-T move  *0 .*resize-pane -x "100%" -y "100%"' || fail "no binding for 0"
$TMUX list-keys -T prefix | grep -q 'display-menu.*Move & Resize' || fail "no Move & Resize in the pane menu"

$TMUX2 new -d -x60 -y12 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
c=$($TMUX list-clients -F '#{client_name}' | head -1)

# A first menu at a fixed place, then a second one with -x L -y L.
$TMUX display-menu -c "$c" -x10 -y6 -T first One o '' Two t '' >/dev/null 2>&1 &
sleep 1
first=$($TMUX2 capture-pane -p)
$TMUX2 send-keys Escape
sleep 1
$TMUX display-menu -c "$c" -xL -yL -T first One o '' Two t '' >/dev/null 2>&1 &
sleep 1
second=$($TMUX2 capture-pane -p)
$TMUX2 send-keys Escape
sleep 1
echo "$first" | grep -q 'One' || fail "no first menu"
[ "$first" = "$second" ] || fail "second menu is not at the place of the first: [$first] [$second]"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
wait
exit 0
