#!/bin/sh
# Fails on tmux 3.8 on purpose: the smallest width of a pane uses its own scrollbar, not the one of the active pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$1" >&2
	$TMUX kill-server 2>/dev/null
	exit 1
}

$TMUX new -d -x 40 -y 10 || exit 1
$TMUX set -g pane-scrollbars on || exit 1
$TMUX splitw -h -d || exit 1
$TMUX set -p -t:.1 pane-scrollbars-style width=10 || exit 1

# Pane 0 is active and its scrollbar is 1 wide. Pane 1 keeps 1 column and
# its own scrollbar of 10, so pane 0 gets 40 - 11 - 1 - 1 columns.
$TMUX resizep -t:.1 -x 1 || exit 1
got=$($TMUX lsp -F '#{pane_width}' | tr '\n' ' ')
[ "$got" = "27 1 " ] || fail "widths $got"

$TMUX kill-server 2>/dev/null
exit 0
