#!/bin/sh

# A popup has no menu of its own: a click of the right button on its top
# border or outside it shows no menu and leaves the popup open.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Press the right button at column $1, row $2 (1-based) of the outer screen
# and keep it down: a menu would stay open until the button goes up.
press3() { $TMUX2 send-keys -l "$(printf '\033[<2;%s;%sM' $1 $2)"; sleep 0.5; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1
# The command waits for the popup to close.
$TMUX display-popup -x 10 -y 14 -w 20 -h 8 -E cat &
sleep 1
# The popup is in the columns 11 to 30 and the rows 7 to 14 (1-based).
$TMUX2 capture-pane -p | grep -q '┌' || fail "no popup"

press3 15 7
$TMUX2 capture-pane -p | grep -q 'Fill Space' && fail "menu from the top border"
$TMUX2 capture-pane -p | grep -q '┌' || fail "popup closed by a click on the top border"

press3 50 15
$TMUX2 capture-pane -p | grep -q 'Fill Space' && fail "menu from outside the popup"
$TMUX2 capture-pane -p | grep -q '┌' || fail "popup closed by a click outside"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
