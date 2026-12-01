#!/bin/sh

# A pane under an open menu still shows its output around the menu, and
# the output does not draw over the menu.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

# The pane waits for the menu, then fills its screen with Z.
$TMUX -f/dev/null new -d -x40 -y10 \
	"sleep 3; i=0; while [ \$i -lt 400 ]; do printf Z; i=\$((i+1)); done; sleep 100" || exit 1
$TMUX2 -f/dev/null new -d -x40 -y11 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
c=$($TMUX list-clients -F '#{client_name}' | head -1)
# display-menu waits until the menu closes, so run it in the background.
$TMUX display-menu -c "$c" -x0 -y0 First a '' Second b '' >/dev/null 2>&1 &
sleep 4
got=$($TMUX2 capture-pane -p | sed -n 2p)

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
wait
case "$got" in
*'First  (a)'*ZZZZ*) exit 0 ;;
esac
echo "line 2: [$got]"
exit 1
