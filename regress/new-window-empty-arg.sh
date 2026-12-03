#!/bin/sh

# tmux 25060c3fa5 "Fix empty argument to splitw/newp and add -k to
# copy-mode": an empty command string makes an empty pane (one with no
# process) for new-window as it does for split-window, and copy-mode takes -k.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

$TMUX new-window -d '' || fail "new-window with an empty command"
[ "$($TMUX list-windows | wc -l)" = 2 ] || fail "no new window for an empty command"
[ -z "$($TMUX display -p -t:1 '#{pane_pid}')" ] || fail "new-window: the pane has a process"

$TMUX split-window -d -t:0 '' || fail "split-window with an empty command"
[ "$($TMUX list-panes -t:0 | wc -l)" = 2 ] || fail "no new pane for an empty command"
[ -z "$($TMUX display -p -t:0.1 '#{pane_pid}')" ] || fail "split-window: the pane has a process"

$TMUX copy-mode -k || fail "copy-mode -k"
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || fail "copy-mode -k did not enter copy mode"

$TMUX kill-server 2>/dev/null
exit 0
