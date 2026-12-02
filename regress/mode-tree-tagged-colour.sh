#!/bin/sh

# A tagged line of a tree mode is drawn in the theme colour cyan (tmux
# 73fd01c986); it was drawn in bold. The unselected line and the selected line
# both change, and the colour goes back when the tag is removed. The window of
# the marked pane is magenta.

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
# The colour of themecyan as the outer server draws it (RGB).
CYAN='38;2;0;170;170m'

$TMUX new -d -x70 -y20 -s main -n first cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -n second cat || exit 1
$TMUX set -s theme dark || exit 1
$TMUX set -s dark-theme-cyan '#00aaaa' || exit 1
$TMUX2 new -d -x70 -y20 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

$TMUX choose-tree -w -t main:0.0 || exit 1
sleep 1
screen | grep -q "$CYAN" && fail "cyan before the tag"

# C-t tags the session (a line that is not selected); t tags the selected
# window (the session is untagged then).
$TMUX send-keys -t main:0.0 C-t
sleep 1
screen | grep -q "${CYAN}main" || fail "tagged session not cyan"
$TMUX send-keys -t main:0.0 t
sleep 1
screen | grep -q "${CYAN}.*first" || fail "selected tagged window not cyan"
screen | grep -q "${CYAN}main" && fail "session still cyan"
$TMUX send-keys -t main:0.0 T
sleep 1
screen | grep -q "$CYAN" && fail "cyan after the tags are removed"
$TMUX send-keys -t main:0.0 q
sleep 1

# The window of the marked pane is magenta in the default tree format (it was
# reverse); window 1 is the selected line.
MAGENTA='38;2;170;0;170m'
$TMUX set -s dark-theme-magenta '#aa00aa' || exit 1
$TMUX select-pane -m -t main:0.0 || exit 1
$TMUX select-window -t main:1 || exit 1
$TMUX choose-tree -w -t main:1.0 || exit 1
sleep 1
screen | grep -q "${MAGENTA}first" || fail "marked window not magenta"
$TMUX select-pane -M || exit 1
$TMUX send-keys -t main:1.0 q
sleep 1
$TMUX choose-tree -w -t main:1.0 || exit 1
sleep 1
screen | grep -q "$MAGENTA" && fail "magenta without a marked pane"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
