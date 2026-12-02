#!/bin/sh

# split-window takes -B border-lines (as new-pane does): the new pane gets
# that pane-border-lines, a bad value is an error, and the usage lists it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new-session -d -x80 -y24 cat || exit 1

$TMUX split-window -d -B double cat || fail "split-window -B double failed"
got=$($TMUX show-options -p -v -t :0.1 pane-border-lines)
[ "$got" = "double" ] || fail "pane-border-lines of the new pane is '$got'"

$TMUX split-window -d -B bad cat 2>/dev/null && fail "split-window -B bad worked"
[ "$($TMUX list-panes | wc -l)" -eq 2 ] || fail "a pane was made for -B bad"

$TMUX list-commands split-window | grep -q -F '[-B border-lines]' ||
	fail "usage does not list -B"

$TMUX kill-server
exit 0
