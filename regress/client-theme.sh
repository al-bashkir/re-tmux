#!/bin/sh

# A client asks its terminal for the theme (CSI ? 996 n) and subscribes to
# changes (mode 2031). The theme from the terminal is client_theme, and the
# client-dark-theme and client-light-theme hooks run when it changes. The
# terminal here is an outer server, which knows the theme from window-style.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
theme() { $TMUX2 list-clients -F '#{client_theme}'; }

$TMUX2 new -d -x40 -y10 cat || exit 1
$TMUX2 set-hook -g client-dark-theme 'set -g @hook dark' || exit 1
$TMUX2 set-hook -g client-light-theme 'set -g @hook light' || exit 1
$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g window-style bg=black || exit 1
$TMUX neww -d "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
$TMUX select-window -t:1
sleep 1

[ "$(theme)" = dark ] || fail "dark: '$(theme)'"
[ "$($TMUX2 show -gv @hook)" = dark ] || fail "dark hook: '$($TMUX2 show -gv @hook)'"

$TMUX set -g window-style bg=white || exit 1
sleep 1
[ "$(theme)" = light ] || fail "light: '$(theme)'"
[ "$($TMUX2 show -gv @hook)" = light ] || fail "light hook: '$($TMUX2 show -gv @hook)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
