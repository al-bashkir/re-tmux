#!/bin/sh

# A menu belongs to the window, so every client on the window shows it, but a
# read-only client cannot pick an item: its keys and mouse clicks leave the
# menu open and run nothing. A normal client on the same window can pick.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; $TMUX3 kill-server 2>/dev/null; exit 1; }
picked() { $TMUX show -gqv @picked; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
$TMUX3 new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach -r" || exit 1
sleep 1

$TMUX display-menu -M -x0 -y0 Set s 'set -g @picked yes' || fail "display-menu"
sleep 1
$TMUX3 capture-pane -p | grep -q 'Set' || fail "no menu on the read-only client"

# The read-only client sends the item key, Enter and a click on the item row.
$TMUX3 send-keys s
sleep 1
[ -z "$(picked)" ] || fail "key from the read-only client picked the item"
$TMUX3 send-keys Enter
sleep 1
[ -z "$(picked)" ] || fail "Enter from the read-only client picked the item"
$TMUX3 send-keys -l "$(printf '\033[<0;3;2M\033[<0;3;2m')"
sleep 1
[ -z "$(picked)" ] || fail "click from the read-only client picked the item"
$TMUX2 capture-pane -p | grep -q 'Set' || fail "the menu was closed by the read-only client"

# A normal client picks the item.
$TMUX2 send-keys s
sleep 1
[ "$(picked)" = yes ] || fail "key from the normal client did not pick the item"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null
exit 0
