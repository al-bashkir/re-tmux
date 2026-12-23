#!/bin/sh

# The theme report of the terminal of the client (CSI ? 997 ; 1 n) is handled
# also while a popup is open, so the client-dark-theme hook runs.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set-hook -g client-dark-theme 'set -g @dark yes' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Without a popup the report runs the hook.
$TMUX2 send-keys -l "$(printf '\033[?997;1n')"
sleep 0.5
[ "$($TMUX show -gqv @dark)" = yes ] || fail "no hook without a popup"
$TMUX set -g @dark no

# A hook runs only when the theme changes, so report the other theme.
$TMUX set-hook -g client-light-theme 'set -g @light yes' || exit 1
$TMUX display-popup -w 20 -h 5 -E 'sleep 100' &
sleep 1
$TMUX2 send-keys -l "$(printf '\033[?997;2n')"
sleep 0.5
[ "$($TMUX show -gqv @light)" = yes ] || fail "no hook with a popup open"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
