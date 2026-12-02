#!/bin/sh

# tree-mode-selection-style applies to the entire selected line (tmux
# 468c2942a3): the key, the lines of the tree, the + and the separator have
# the colours of the style, not the grey, green and red of the other lines.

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
$TMUX2 new -d -x70 -y20 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

$TMUX set -gw tree-mode-selection-style 'fg=#ffeedd,bg=#102030' || exit 1
$TMUX choose-tree -w -t main:0.0 || exit 1
sleep 1

# The selected line is the window "first", key (1). Grey is #b3b3b3.
selected=$(screen | grep '(1)')
[ -n "$selected" ] || fail "no selected line"
echo "$selected" | grep -q '38;2;255;238;221' || fail "selected line has no style colour"
echo "$selected" | grep -q '38;2;179;179;179' && fail "selected line has grey"
echo "$selected" | grep -q '38;2;154;205;50' && fail "selected line has green"
# The other lines keep their colours.
screen | grep '(2)' | grep -q '38;2;179;179;179' || fail "other line has no grey"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
