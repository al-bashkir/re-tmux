#!/bin/sh

# A pane that asked for theme updates (mode 2031) and has exited (remain-on-exit)
# is not sent one when the theme of the client changes: the server must live.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15
cd $D || exit 1

fail() { echo "$1"; exit 1; }
theme() { $TMUX2 list-clients -F '#{client_theme}'; }

$TMUX2 new -d -x40 -y10 "printf '\033[?2031h'; sleep 2" || exit 1
$TMUX2 set -g remain-on-exit on || exit 1
$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g window-style bg=black || exit 1
$TMUX neww -d "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
$TMUX select-window -t:1
sleep 1
[ "$(theme)" = dark ] || fail "dark: '$(theme)'"

# Let the pane exit, then change the theme.
sleep 2
[ "$($TMUX2 display -p '#{pane_dead}')" = 1 ] || fail "the pane did not exit"
$TMUX set -g window-style bg=white || exit 1
sleep 1
[ "$(theme)" = light ] || fail "light: '$(theme)'"
[ "$($TMUX2 display -p alive 2>&1)" = alive ] || fail "the server is gone"
ls $D/*panic* >/dev/null 2>&1 && fail "panic"

exit 0
