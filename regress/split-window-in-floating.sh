#!/bin/sh

# split-window with a floating pane as the target makes a new floating pane
# instead of refusing (tmux 79f0f97495). A tiled target still makes a tiled
# pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# count flag: panes of the window with #{pane_floating_flag} = flag.
count() { $TMUX list-panes -t0 -F '#{pane_floating_flag}' | grep -c "^$1\$"; }

$TMUX new -d -x80 -y24 -s main cat || exit 1
$TMUX new-pane -t0 -d cat || fail "new-pane failed"
[ "$(count 1)" = 1 ] || fail "new-pane: not one floating pane"
[ "$(count 0)" = 1 ] || fail "new-pane: not one tiled pane"

fp=$($TMUX list-panes -t0 -F '#{pane_floating_flag} #{pane_id}' | while read -r f id; do
	[ "$f" = 1 ] && echo "$id"
done)
[ -n "$fp" ] || fail "no floating pane id"

$TMUX split-window -d -t "$fp" cat || fail "split-window in the floating pane failed"
[ "$(count 1)" = 2 ] || fail "split-window in a floating pane: not two floating panes"
[ "$(count 0)" = 1 ] || fail "split-window in a floating pane: tiled pane count changed"

tp=$($TMUX list-panes -t0 -F '#{pane_floating_flag} #{pane_id}' | while read -r f id; do
	[ "$f" = 0 ] && echo "$id"
done)
$TMUX split-window -d -t "$tp" cat || fail "split-window in the tiled pane failed"
[ "$(count 1)" = 2 ] || fail "split-window in a tiled pane: floating panes changed"
[ "$(count 0)" = 2 ] || fail "split-window in a tiled pane: not two tiled panes"

$TMUX kill-server 2>/dev/null
exit 0
