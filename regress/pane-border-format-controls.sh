#!/bin/sh

# The default pane-border-format has a zoom control ([z] or [u]) and a kill
# control ([x]) at the right when mouse is on, bound to MouseDown1Control8 and
# MouseDown1Control9 in the root table.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send a click, as SGR sequences, to the client that runs in the outer server.
click() { $TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"; sleep 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1

$TMUX list-keys -T root | grep -q 'MouseDown1Control9 .*display-menu' ||
	fail "no MouseDown1Control9 binding"
$TMUX list-keys -T root | grep -q 'MouseDown1Control8 .*resize-pane -Z' ||
	fail "no MouseDown1Control8 binding"

# Without mouse the format has no controls; with mouse it has both.
$TMUX set -g pane-border-status top || exit 1
$TMUX set -g mouse off || exit 1
out=$($TMUX display -p '#{T:pane-border-format}') || exit 1
case "$out" in *'[x]'*) fail "controls without mouse: $out" ;; esac
$TMUX set -g mouse on || exit 1
out=$($TMUX display -p '#{T:pane-border-format}') || exit 1
case "$out" in *'[z]'*'[x]'*) ;; *) fail "no controls with mouse: $out" ;; esac

# A click on [z] zooms the pane. The text is at the right end of the top row:
# [z] is in columns 35 to 37, [x] in 38 to 40 (1-based).
$TMUX split-window -v cat || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
click 36 1
[ "$($TMUX display -p '#{window_zoomed_flag}')" = 1 ] || fail "click on [z] did not zoom"
click 36 1
[ "$($TMUX display -p '#{window_zoomed_flag}')" = 0 ] || fail "click on [u] did not unzoom"

# A click on [x] opens the kill menu; "n" closes it, "y" kills the pane.
click 39 1
$TMUX2 send-keys n
sleep 1
[ "$($TMUX list-panes | wc -l)" -eq 2 ] || fail "n killed the pane"
click 39 1
$TMUX2 send-keys y
sleep 1
[ "$($TMUX list-panes | wc -l)" -eq 1 ] || fail "y did not kill the pane"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
