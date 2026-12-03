#!/bin/sh

# The tree modes draw their builtin parts with theme colours: the key, the
# prefix, the separator and the help keys in themelightgrey, the - of an
# expanded item in themered and the + of a collapsed item in themegreen, and
# the borders of the preview and of the help in tree-mode-border-style. The
# server options give the colours of the theme; an outer server shows the
# colours that the client draws (RGB, because the outer server is a terminal
# with RGB colours).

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

$TMUX new -d -x70 -y40 -s main cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -n second cat || exit 1
$TMUX set -s theme dark || exit 1
$TMUX set -s dark-theme-light-grey '#102030' || exit 1
$TMUX set -s dark-theme-red '#aa0000' || exit 1
$TMUX set -s dark-theme-green '#00bb00' || exit 1
$TMUX set -g tree-mode-border-style 'fg=#445566' || fail "tree-mode-border-style"
$TMUX2 new -d -x70 -y40 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

$TMUX choose-tree -t:0.0 || exit 1
sleep 1
screen | grep -q '38;2;16;32;48m(0) ' || fail "no light grey key"
screen | grep -q '38;2;170;0;0m-' || fail "no red - of an expanded item"
screen | grep -q '38;2;16;32;48m: ' || fail "no light grey separator"
# The border of the preview and the label of the pane in the preview.
screen | grep -q '38;2;68;85;102m' || fail "no border colour"
screen | grep -q '38;2;170;0;0m0:' || fail "no red label"

$TMUX2 send-keys F1
sleep 1
screen | grep -q 'Move cursor up' || fail "no help"
screen | grep -q '38;2;16;32;48m *Up, k' || fail "no light grey help key"
$TMUX2 send-keys q
sleep 1
$TMUX2 send-keys q
sleep 1

# Collapsed sessions are + (the selected line is drawn in the style of the mode).
$TMUX new -d -s other cat || exit 1
$TMUX choose-tree -s -t main:0.0 || exit 1
sleep 1
screen | grep -q '38;2;0;187;0m+' || fail "no green + of a collapsed item"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
