#!/bin/sh

# A window pane has a reference count (tmux 3f065cf789): killing a pane takes
# the last reference and the pane is freed then, which the debug log says. A
# pane that is not killed is not freed, and the other pane works as before.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -rf "$DIR"; exit 1; }

# The server of the tested tmux writes its log in the current directory.
cd "$DIR" || exit 1
$TMUX -vv new -d -x80 -y24 -s main 'sleep 100' || fail "new"
$TMUX splitw -d 'sleep 100' || fail "splitw"
log() { cat "$DIR"/tmux-server-*.log; }

log | grep -q 'pane %1 freed' && fail "pane freed before it was killed"
$TMUX kill-pane -t %1 || fail "kill-pane"
sleep 1
log | grep -q 'pane %1 freed (0 references)' || fail "no 'pane %1 freed (0 references)' in the log"
log | grep -q 'pane %0 freed' && fail "pane %0 freed"
[ "$($TMUX list-panes -F '#{pane_id}')" = %0 ] || fail "panes: $($TMUX list-panes -F '#{pane_id}')"

# Destroying the window frees the last pane.
$TMUX kill-server 2>/dev/null
sleep 1
log | grep -q 'pane %0 freed (0 references)' || fail "no 'pane %0 freed (0 references)' at the end"

rm -rf "$DIR"
exit 0
