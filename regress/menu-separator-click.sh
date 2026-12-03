#!/bin/sh

# A click on a separator line of a menu closes the menu and does not stop the
# server (a separator has an empty name and no command).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The menu is on the top rows: border, First, separator, Second, border.
$TMUX display-menu -M -x0 -y0 First a 'set -g @x first' '' Second b 'set -g @x second' &
sleep 1
$TMUX2 capture-pane -p | head -5 | grep -q 'Second' || fail "no menu on the screen"

# Click on the separator line (row 3, 1-based).
$TMUX2 send-keys -l "$(printf '\033[<0;3;3M\033[<0;3;3m')"
sleep 1
[ "$($TMUX display -p ok)" = ok ] || fail "server stopped after a click on a separator"
$TMUX2 capture-pane -p | head -5 | grep -q 'Second' && fail "the menu is still open"
[ -z "$($TMUX show -gqv @x)" ] || fail "a click on a separator ran a command"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
