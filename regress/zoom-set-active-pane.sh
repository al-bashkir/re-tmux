#!/bin/sh

# Making another pane the active pane of a zoomed window (with select-pane, or
# with last-pane) unzooms the window; select-pane -Z keeps the zoom.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
zoomed() { $TMUX display -p '#{window_zoomed_flag}'; }
active() { $TMUX display -p '#{pane_index}'; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1

# Zoom pane 0, then select pane 1.
$TMUX resize-pane -Z || exit 1
[ "$(zoomed)" = 1 ] || fail "not zoomed"
$TMUX select-pane -t :.1 || fail "select-pane"
[ "$(active)" = 1 ] || fail "pane 1 not active: $(active)"
[ "$(zoomed)" = 0 ] || fail "select-pane left the window zoomed"

# With -Z the window stays zoomed.
$TMUX resize-pane -Z || exit 1
[ "$(zoomed)" = 1 ] || fail "not zoomed again"
$TMUX select-pane -Z -t :.2 || fail "select-pane -Z"
[ "$(active)" = 2 ] || fail "pane 2 not active: $(active)"
[ "$(zoomed)" = 1 ] || fail "select-pane -Z unzoomed the window"

# last-pane in a zoomed window.
$TMUX last-pane || fail "last-pane"
[ "$(active)" = 1 ] || fail "last-pane gave pane $(active)"

$TMUX kill-server 2>/dev/null
exit 0
