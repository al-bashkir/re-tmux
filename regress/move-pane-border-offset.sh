#!/bin/sh

# move-pane -X -Y give the position of the border of a floating pane, so the
# pane is 1 more right and down unless its pane-border-lines is none, and the
# pane may be moved as far left or up as the size of the window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
geom() { $TMUX display -p -t "$1" '#{pane_width}x#{pane_height}@#{pane_left},#{pane_top}'; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -d -x 20 -y 10 -X 5 -Y 3 cat || exit 1
[ "$(geom :.1)" = "18x8@6,4" ] || fail "new: $(geom :.1)"

$TMUX move-pane -t :.1 -X 20 -Y 10 || fail "move -X -Y"
[ "$(geom :.1)" = "18x8@21,11" ] || fail "move -X -Y: $(geom :.1)"

# The lower limit is the size of the window, not the size of the pane.
$TMUX move-pane -t :.1 -X -50 -Y -15 || fail "move far left"
[ "$(geom :.1)" = "18x8@-49,-14" ] || fail "move far left: $(geom :.1)"
$TMUX move-pane -t :.1 -X -81 2>/dev/null && fail "-X -81 accepted"

# With no border the position is the position of the pane.
$TMUX set -p -t :.1 pane-border-lines none || fail "set pane-border-lines"
$TMUX move-pane -t :.1 -X 20 -Y 10 || fail "move -X -Y, no border"
[ "$(geom :.1)" = "18x8@20,10" ] || fail "no border: $(geom :.1)"

$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped"
$TMUX kill-server 2>/dev/null
exit 0
