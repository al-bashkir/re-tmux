#!/bin/sh

# Fails on tmux 3.8 on purpose: popups are modal panes with their mouse rules
# A modal pane is moved by a drag that starts on its border, a waiting popup is
# not.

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
# The command waits for the popup to close.
$TMUX display-popup -x 10 -y 14 -w 20 -h 8 -E cat &
sleep 1
# The popup is in the columns 11 to 30 and the rows 7 to 14 (1-based).
[ "$(top)" = "7" ] || fail "start: $(top)"

drag() {
	mouse 0 M 15 $1
	mouse 32 M 16 $1
	mouse 32 M 16 $2
	mouse 0 m 16 $2
}

# display-popup waits for its command: the mouse goes to the pane at once, not
# through the key bindings, so a drag of its border does not move it.
drag 7 9
[ "$(top)" = "7" ] || fail "border drag of a waiting popup: $(top)"

# A modal pane that nothing waits for moves when its border is dragged.
$TMUX kill-pane -a -t :.0 || exit 1
sleep 0.3
$TMUX new-pane -O -x 20 -y 8 -X 10 -Y 6 cat || exit 1
sleep 1
from=$(top)
[ -n "$from" ] || fail "no modal pane"
drag $from $((from + 2))
[ "$(top)" = "$((from + 2))" ] || fail "border drag: $(top), from $from"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
