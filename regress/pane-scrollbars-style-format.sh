#!/bin/sh

# pane-scrollbars-style may hold a format: it is expanded before it is parsed,
# so the width and the colour of the scrollbar come from the expanded text.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
geom() { $TMUX display -p -t "$1" '#{pane_width} #{pane_left}'; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
[ "$(geom :.0)" = "39 0" ] || fail "default: $(geom :.0)"

$TMUX set -wg pane-scrollbars-style 'bg=#{?#{==:1,1},red,blue},fg=red,width=#{?#{==:1,1},2,1},pad=1' ||
	fail "set format"
[ "$(geom :.0)" = "37 0" ] || fail "width 2 pad 1 from a format: $(geom :.0)"

# A format that does not give a style leaves the default style.
$TMUX set -wg pane-scrollbars-style '#{?#{==:1,1},width=x,width=3}' || fail "set bad format"
[ "$(geom :.0)" = "39 0" ] || fail "bad expanded style: $(geom :.0)"

# The scrollbar is drawn in the colour from the format.
$TMUX set -wg pane-scrollbars-style 'bg=#{?#{==:1,1},red,blue},fg=red,width=2,pad=1'
$TMUX set -wg pane-scrollbars-position left
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
line=$($TMUX2 capture-pane -pe|head -1)
want="$(printf '\033[31m\033[41m  \033[39m\033[49m')"
case "$line" in "$want"*) ;; *) fail "scrollbar not drawn in red: $line" ;; esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
