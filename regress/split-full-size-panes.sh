#!/bin/sh

# Full-size splits resize every child cell; the running count of
# available cells wraps for the last child and must not panic.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y24 || exit 1
$TMUX splitw -d -h || exit 1
$TMUX splitw -d -f -h || exit 1
$TMUX splitw -d -f -v || exit 1
[ "$($TMUX lsp -F '#{pane_id}' | wc -l)" -eq 4 ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
