#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 clears a status message when the mouse moves.

# A move of the mouse with no button leaves the status message; a press of a
# button clears it.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
trap '$TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null' EXIT

fail() { echo "$1" >&2; exit 1; }

$TMUX new-session -d -x 40 -y 10 'cat' || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new-session -d -x 40 -y 10 "env TERM=xterm-256color $TMUX attach" ||
    exit 1
$TMUX2 set -g status off || exit 1
wait_for_clients 1 $TMUX || fail "no client"

shown() { $TMUX2 capture-pane -p | tail -n 1 | grep -c THEMESSAGE || :; }
$TMUX display-message -d 0 THEMESSAGE || exit 1
wait_for_output 1 shown || fail "no message"

# Moves (button 35). Nothing shows that they were handled, so wait a moment.
$TMUX2 send-keys -l "$(printf '\033[<35;5;3M\033[<35;6;3M')"
$TMUX2 send-keys -l "$(printf '\033[<35;7;3M')"
sleep 0.5
[ "$(shown)" = 1 ] || fail "the move cleared the message"

$TMUX2 send-keys -l "$(printf '\033[<0;5;3M\033[<0;5;3m')"
wait_for_output 0 shown || fail "the press did not clear the message"
exit 0
