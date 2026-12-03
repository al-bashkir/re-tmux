#!/bin/sh

. ./regress-common.inc

# A left scrollbar with a pad must leave PANE_MINIMUM columns for the pane
# (the pad counts), and a pane-scrollbars-style that sets only some of the
# parameters keeps the others from the default of the option (bg=black,
# fg=white).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
geom() { $TMUX display -p -t "$1" '#{pane_width} #{pane_left}'; }

# Window of 3 columns: scrollbar 2 + pad 1 leaves no column for the pane.
$TMUX new -d -x3 -y5 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
$TMUX set -wg pane-scrollbars-position left || exit 1
$TMUX set -wg pane-scrollbars-style 'bg=red,width=2,pad=1' || exit 1
[ "$(geom :.0)" = "1 2" ] || fail "narrow left: $(geom :.0)"
stop_server $TMUX

# A style with only fg and width: the other colour comes from the default of
# the option, so the slider cell has a foreground colour set before the red
# background (black here, themedarkgrey in tmux 3.8).
$TMUX new -d -x20 -y5 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
$TMUX set -wg pane-scrollbars-style 'fg=red,width=2' || exit 1
[ "$(geom :.0)" = "18 0" ] || fail "width 2: $(geom :.0)"
$TMUX2 new -d -x20 -y5 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
line=$($TMUX2 capture-pane -pe | head -1)
esc=$(printf '\033')
echo "$line" | grep -Eq "${esc}\[(3[0-7]|38;[0-9;]+)m${esc}\[41m" ||
	fail "slider has no foreground from the default: $line"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
