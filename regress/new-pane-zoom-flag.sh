#!/bin/sh

# Fails on tmux 3.8 on purpose: new-pane -Z in a zoomed window left it unzoomed.

# new-pane -Z in a zoomed window gives the zoom back, and the next unzoom is
# the end of it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

zoomed() { $TMUX display-message -p '#{window_zoomed_flag}'; }

$TMUX new-session -d -x80 -y24 'exec sleep 100' || exit 1
$TMUX new-pane -d 'exec sleep 100' || exit 1
$TMUX resize-pane -Z -t .0 || exit 1
$TMUX new-pane -dZ 'exec sleep 100' || exit 1
[ "$(zoomed)" = 1 ] || fail "new-pane -dZ: not zoomed"
$TMUX resize-pane -Z || exit 1
[ "$(zoomed)" = 0 ] || fail "new-pane -dZ: still zoomed"

$TMUX kill-server 2>/dev/null
exit 0
