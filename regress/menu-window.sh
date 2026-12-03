#!/bin/sh

. ./regress-common.inc

# A menu belongs to a window, not to the client that opened it: display-menu
# does not wait for the menu, a new menu replaces the open one, the menu is
# hidden while another window is shown and every client that shows the window
# sees it and can use it. A menu bigger than the window is accepted, and the
# menu of a mode opens next to the pane that it belongs to.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null

cleanup() { $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; $TMUX3 kill-server 2>/dev/null; }
fail() { echo "$1"; cleanup; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

# display-menu returns at once (rc 124 is the timeout).
timeout 5 $TMUX display-menu -x0 -y0 First a 'set -g @x first' Second b ''
[ $? = 0 ] || fail "display-menu waited for the menu"
sleep 1
$TMUX2 capture-pane -p | grep -q 'First' || fail "no menu"

# A second menu replaces the first one.
$TMUX display-menu -x0 -y0 -T T2 One 1 'set -g @x one' Two 2 '' || fail "second menu"
sleep 1
$TMUX2 capture-pane -p | grep -q 'One' || fail "no second menu"
$TMUX2 capture-pane -p | grep -q 'First' && fail "the first menu is still shown"

# The menu is hidden while the client shows another window, and shown again.
$TMUX new-window cat || exit 1
sleep 1
$TMUX2 capture-pane -p | grep -q 'One' && fail "menu shown on another window"
$TMUX select-window -t :0 || exit 1
sleep 1
$TMUX2 capture-pane -p | grep -q 'One' || fail "menu not shown again"

# A second client on the window shows the menu and a key from it chooses.
$TMUX3 new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
$TMUX3 capture-pane -p | grep -q 'One' || fail "no menu on the second client"
$TMUX3 send-keys 1
sleep 1
[ "$($TMUX show -gqv @x)" = one ] || fail "key from the second client: @x=$($TMUX show -gqv @x)"
$TMUX2 capture-pane -p | grep -q 'One' && fail "menu still shown after the choice"
$TMUX3 kill-server

# A menu with more lines than the window is accepted and starts at the top.
set --
i=0
while [ $i -lt 30 ]; do
	set -- "$@" "Item$i" "" ""
	i=$((i + 1))
done
$TMUX display-menu -x0 -y3 "$@" || fail "large menu"
sleep 1
$TMUX2 capture-pane -p | sed -n 2p | grep -q 'Item0' || fail "large menu not at the top"
$TMUX2 send-keys Escape
sleep 1
$TMUX2 capture-pane -p | grep -q 'Item0' && fail "large menu not closed"
stop_server $TMUX2

# The menu of a mode opens next to the pane of the mode: choose-tree in the
# right pane, right button on its first line.
stop_server $TMUX
sleep 1
$TMUX new -d -x60 -y20 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX split-window -h cat || exit 1
$TMUX2 new -d -x60 -y20 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
$TMUX choose-tree -w -t 1
sleep 1
$TMUX2 send-keys -l "$(printf '\033[<2;41;2M')"
sleep 1
$TMUX2 capture-pane -p | grep -q '^.\{31\}│ Select' || fail "mode menu not right of the border"

cleanup
exit 0
