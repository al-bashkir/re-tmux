#!/bin/sh

# pane-border-style and pane-active-border-style are window and pane options:
# a value set for a pane (set-option -p) is used for the borders of that pane
# instead of the window value.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
ESC=$(printf '\033')
# top: the border of the first row of the screen of the outer client.
top() { $TMUX2 capture-pane -p -e | head -1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g pane-active-border-style fg=green || exit 1
$TMUX set -g pane-border-style fg=blue || exit 1
$TMUX split-window -h cat || exit 1
$TMUX select-pane -t:.0 || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The upper half of the border belongs to the active first pane: green.
top | grep -q "${ESC}\[32m" || fail "no green border: $(top)"

# A pane option is shown for the pane and not for the window.
$TMUX set -p -t:.0 pane-active-border-style fg=red || fail "set -p pane-active-border-style"
[ "$($TMUX show -pv -t:.0 pane-active-border-style)" = "fg=red" ] || fail "show -p"
[ -z "$($TMUX show -wv -t: pane-active-border-style)" ] || fail "window option changed"
sleep 1
top | grep -q "${ESC}\[31m" || fail "border is not red: $(top)"

$TMUX set -pu -t:.0 pane-active-border-style || fail "set -pu"
sleep 1
top | grep -q "${ESC}\[32m" || fail "border is not green after unset: $(top)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
