#!/bin/sh

# The prefix of a line of a tree mode is a format: the key, then for each level
# below the first a bar (or spaces if the parent is the last child), the
# branch and the - or + of an item with children. choose-tree with panes has
# three levels. The branch ends in an arrow of the ACS characters (tmux
# e56a042153 "Use ACS arrows for tree mode").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX2 capture-pane -p -t0
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}
screen() { LC_ALL=C.UTF-8 $TMUX2 capture-pane -p -t0; }
# line N of the screen matches the extended regular expression
line() { screen | sed -n "$1p" | LC_ALL=C.UTF-8 grep -Eq "$2" || fail "line $1 does not match $2"; }

$TMUX new -d -x80 -y30 -s main cat || exit 1
$TMUX set -g status off || exit 1
$TMUX splitw -d cat || exit 1
$TMUX neww -d -n second cat || exit 1
$TMUX splitw -d -t second cat || exit 1
$TMUX new -d -s other cat || exit 1
$TMUX2 new -d -x80 -y30 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" || exit 1
sleep 1

$TMUX choose-tree -t main:0.0 -N || exit 1
sleep 1
$TMUX2 send-keys M-+
sleep 1

line 1 '^\(0\) - main: 2 windows'
line 2 '^\(1\) ├─→ - 0: '
line 3 '^\(2\) │   ├─→ 0: cat'
line 4 '^\(3\) │   └─→ 1: cat'
line 5 '^\(4\) └─→ - 1: second'
line 6 '^\(5\)     ├─→ 0: cat'
line 7 '^\(6\)     └─→ 1: cat'
line 8 '^\(7\) - other: 1 windows'
line 9 '^\(8\) └─→ - 0: '
line 10 '^\(9\)     └─→ 0: cat'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
