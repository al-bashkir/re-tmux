#!/bin/sh

# tree-mode-selection-style is the style of the selected line in the tree
# modes (tmux 4869a5165a); it follows mode-style by default (#{E:mode-style}).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX2 capture-pane -p -e -t0 | cat -v
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}
screen() { $TMUX2 capture-pane -p -e -t0; }

$TMUX new -d -x70 -y20 -s main -n first cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -n second cat || exit 1

[ "$($TMUX show -gwv tree-mode-selection-style)" = '#{E:mode-style}' ] || fail "default: '$($TMUX show -gwv tree-mode-selection-style)'"

$TMUX2 new -d -x70 -y20 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# The selected line follows mode-style...
$TMUX set -gw mode-style 'bg=#102030' || exit 1
$TMUX choose-tree -w -t main:0.0 || exit 1
sleep 1
screen | grep -q '48;2;16;32;48m' || fail "selected line not in mode-style"
$TMUX send-keys -t main:0.0 q
sleep 1

# ... and has its own style.
$TMUX set -gw tree-mode-selection-style 'bg=#aa5500' || exit 1
$TMUX choose-tree -w -t main:0.0 || exit 1
sleep 1
screen | grep -q '48;2;170;85;0m' || fail "selected line not in tree-mode-selection-style"
screen | grep -q '48;2;16;32;48m' && fail "selected line still in mode-style"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
