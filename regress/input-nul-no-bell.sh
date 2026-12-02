#!/bin/sh

# A NUL character from a program does nothing; only BEL rings the bell of the
# window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g monitor-bell on

# The window with the NUL is not the current one.
$TMUX new-window -d -n nul 'printf "\000"; sleep 100' || fail "new-window nul"
$TMUX new-window -d -n bel 'printf "\007"; sleep 100' || fail "new-window bel"
sleep 1

[ "$($TMUX display -p -t :bel '#{window_bell_flag}')" = 1 ] ||
    fail "BEL did not ring the bell"
[ "$($TMUX display -p -t :nul '#{window_bell_flag}')" = 0 ] ||
    fail "NUL rang the bell"

$TMUX kill-server 2>/dev/null
exit 0
