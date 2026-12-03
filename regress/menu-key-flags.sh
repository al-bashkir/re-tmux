#!/bin/sh

# The key of a menu item is compared without its flags, like the key that was
# pressed (tmux d384557b63 "Remove flags from both keys for menus"). The key
# Up has the cursor flag, so an item with the key Up is chosen by the Up key
# instead of the key moving the choice.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
picked() { $TMUX show -gqv @picked; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

# The first item is the one chosen by the menu; the item with the key Up is the
# second one, so moving the choice would not pick it.
$TMUX display-menu -x0 -y0 First f 'set -g @picked first' Second Up 'set -g @picked up' || fail "display-menu"
sleep 1
$TMUX2 send-keys Up
sleep 1
[ "$(picked)" = up ] || fail "Up did not choose the item with key Up: '$(picked)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
