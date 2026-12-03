#!/bin/sh

# The big digits of the clock are # characters in the colour of the clock as
# both the foreground and the background, so they show on a terminal without
# colours (a client with TERM=vt100 or TERM=dumb, where the colour is lost).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1
$TMUX set -g status off
$TMUX set -w clock-mode-colour red
$TMUX clock-mode
sleep 1

$TMUX2 new -d -x60 -y12 "env TERM=vt100 $TMUX attach" || exit 1
sleep 1
n=$($TMUX2 capture-pane -p | tr -cd '#' | wc -c)
[ "$n" -ge 10 ] || fail "# on the client with TERM=vt100: $n"

$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null
exit 0
