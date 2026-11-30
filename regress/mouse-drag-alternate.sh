#!/bin/sh

# A drag with button 1 enters copy mode in a pane which is on the alternate
# screen (the wheel does not, see mouse-wheel-alternate.sh).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send a press and a drag (the button is still down), as SGR sequences, to the
# client that runs in the outer server.
drag() { $TMUX2 send-keys -l "$(printf '\033[<0;10;5M\033[<32;14;5M')"; sleep 1; }

$TMUX new -d -x80 -y24 "printf '\033[?1049h'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
[ "$($TMUX display -p '#{alternate_on}')" = 1 ] || fail "not on the alternate screen"

drag
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || fail "alternate screen: no copy mode"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
