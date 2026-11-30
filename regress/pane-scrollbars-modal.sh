#!/bin/sh

# With pane-scrollbars modal, a pane has a scrollbar column only while it is in
# a mode (tmux 3.6 behaviour; later versions replace "modal" by auto-hide).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

geom() { $TMUX display -p -t "$1" '#{pane_width} #{pane_left}'; }

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX set -wg pane-scrollbars modal || exit 1
[ "$(geom :.0)" = "40 0" ] || { echo "modal: $(geom :.0)"; exit 1; }
$TMUX copy-mode || exit 1
[ "$(geom :.0)" = "39 0" ] || { echo "modal in mode: $(geom :.0)"; exit 1; }
$TMUX send-keys -X cancel
[ "$(geom :.0)" = "40 0" ] || { echo "modal after mode: $(geom :.0)"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
