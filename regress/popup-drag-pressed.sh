#!/bin/sh

# A drag that starts in a popup and goes on over the border of the popup while
# the button is still pressed does not move the popup.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send a mouse event ($1 is the button code, $2 M or m, then column and row) as
# SGR sequence to the client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf '\033[<%s;%s;%s%s' $1 $3 $4 $2)"; sleep 0.3; }
# The row of the top border of the popup in the outer screen.
top() { $TMUX2 capture-pane -p | grep -n '┌' | cut -d: -f1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1
# The command waits for the popup to close. The program in the popup asks for
# all mouse events (SGR), so the events that go over the border are sent to it.
$TMUX display-popup -x 10 -y 14 -w 20 -h 8 -E "printf '\\033[?1003h\\033[?1006h'; cat" &
sleep 1
# The popup is in the columns 11 to 30 and the rows 7 to 14 (1-based).
[ "$(top)" = "7" ] || fail "start: $(top)"

# Press inside, drag, go on over the left border and on.
mouse 0 M 18 12
mouse 32 M 19 12
mouse 32 M 11 12
mouse 32 M 25 16
mouse 0 m 25 16
[ "$(top)" = "7" ] || fail "inside drag: $(top)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
