#!/bin/sh

# The width and pad parameters of pane-scrollbars-style set how many columns
# the scrollbar and the gap between it and the pane use.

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

$TMUX set -wg pane-scrollbars-style 'bg=red,fg=red,width=2,pad=1' || fail "set width and pad"
[ "$(geom :.0)" = "37 0" ] || fail "width 2 pad 1: $(geom :.0)"
$TMUX set -wg pane-scrollbars-position left || fail "set position"
[ "$(geom :.0)" = "37 3" ] || fail "left: $(geom :.0)"
$TMUX splitw -h cat || exit 1
[ "$(geom :.0)" = "17 3" ] || fail "split 0: $(geom :.0)"
[ "$(geom :.1)" = "16 24" ] || fail "split 1: $(geom :.1)"
$TMUX kill-pane -t :.1

# A width of 0 is replaced by the default, a missing pad is 0.
$TMUX set -wg pane-scrollbars-position right
$TMUX set -wg pane-scrollbars-style 'width=0' || fail "width 0"
[ "$(geom :.0)" = "39 0" ] || fail "width 0: $(geom :.0)"
$TMUX set -wg pane-scrollbars-style 'bg=red,width=3' || fail "width 3"
[ "$(geom :.0)" = "37 0" ] || fail "width 3: $(geom :.0)"
$TMUX set -wg pane-scrollbars-style 'width=x' 2>/dev/null && fail "width=x accepted"
$TMUX set -wg pane-scrollbars-style 'pad=-1' 2>/dev/null && fail "pad=-1 accepted"

# The scrollbar is drawn with the set width, then the padding in the default style.
$TMUX set -wg pane-scrollbars-style 'bg=red,fg=red,width=2,pad=1'
$TMUX set -wg pane-scrollbars-position left
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
line=$($TMUX2 capture-pane -pe|head -1)
want="$(printf '\033[31m\033[41m  \033[39m\033[49m')"
case "$line" in "$want"*) ;; *) fail "scrollbar not drawn as 2 columns and 1 pad: $line" ;; esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
