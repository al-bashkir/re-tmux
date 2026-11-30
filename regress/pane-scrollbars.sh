#!/bin/sh

# pane-scrollbars on reserves a column for a scrollbar in each pane, at the side
# set by pane-scrollbars-position, and draws it in pane-scrollbars-style.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
geom() { $TMUX display -p -t "$1" '#{pane_width} #{pane_left}'; }

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
[ "$($TMUX show -gwv pane-scrollbars)" = off ] || fail "default is not off"
[ "$($TMUX show -gwv pane-scrollbars-position)" = right ] || fail "default position is not right"
[ "$(geom :.0)" = "40 0" ] || fail "off: $(geom :.0)"

# Always on, on the right: the pane loses a column, split panes too.
$TMUX set -wg pane-scrollbars on || exit 1
[ "$(geom :.0)" = "39 0" ] || fail "on: $(geom :.0)"
$TMUX splitw -h cat || exit 1
[ "$(geom :.0)" = "19 0" ] || fail "split 0: $(geom :.0)"
[ "$(geom :.1)" = "18 21" ] || fail "split 1: $(geom :.1)"
$TMUX kill-pane -t :.1

# On the left the pane starts one column further right.
$TMUX set -wg pane-scrollbars-position left || exit 1
[ "$(geom :.0)" = "39 1" ] || fail "left: $(geom :.0)"
$TMUX set -wg pane-scrollbars-position right

# The scrollbar is drawn on the right-hand column in the configured style.
$TMUX set -wg pane-scrollbars on
$TMUX set -wg pane-scrollbars-style 'bg=red,fg=red'
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
line=$($TMUX2 capture-pane -pe|head -1)
case "$line" in *"$(printf '\033[41m')"*) ;; *) fail "no scrollbar drawn: $line" ;; esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
