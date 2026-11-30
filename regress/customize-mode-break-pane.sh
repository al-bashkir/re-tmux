#!/bin/sh

# Breaking a pane that is in customize-mode into its own window must not
# crash (the mode rebuilds while the new window has no session yet).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s a -x80 -y24 || exit 1
side=$($TMUX split-window -d -P -F '#{pane_id}' -t a:0 cat) || exit 1
$TMUX customize-mode -t "$side" || exit 1
$TMUX break-pane -d -s "$side" || exit 1
$TMUX has || exit 1
[ "$($TMUX display -p -t "$side" '#{pane_mode}')" = "options-mode" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
