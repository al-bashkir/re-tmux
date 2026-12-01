#!/bin/sh

# pane-border-status top-floating and bottom-floating show the status line of
# floating panes only (tmux 7a18fa281d): the tiled panes keep their whole
# height and have no status line. The option has pane scope: a floating pane
# can have its own value (top, bottom, off or one of the -floating ones); a
# floating pane that has none uses the window value.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g pane-border-format 'ST-#{pane_id}' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX new-pane -d -x 30 -y 10 -X 20 -Y 6 'sleep 100' || fail "new-pane"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# tiled: the heights of the tiled panes %0 and %1.
tiled() { $TMUX list-panes -F '#{pane_id}:#{pane_height}' | head -n 2 | tr '\n' ' '; }
# status: the status lines on the outer screen, as a list of pane ids.
status() { $TMUX2 capture-pane -p -t a | grep -o 'ST-%[0-9]*' | tr '\n' ' '; }
# row: the row of the outer screen where the status line of a pane is.
row() { $TMUX2 capture-pane -p -t a | grep -n "ST-$1" | cut -d: -f1; }

[ "$(status)" = "" ] || fail "off: status '$(status)'"
off=$(tiled)

$TMUX set -g pane-border-status top-floating || fail "set top-floating"
sleep 0.5
[ "$($TMUX show -gv pane-border-status)" = top-floating ] || fail "show: $($TMUX show -gv pane-border-status)"
[ "$(tiled)" = "$off" ] || fail "top-floating: tiled panes '$(tiled)', want '$off'"
[ "$(status)" = "ST-%2 " ] || fail "top-floating: status '$(status)'"
top=$(row %2)
[ -n "$top" ] || fail "top-floating: no row"

$TMUX set -g pane-border-status bottom-floating || fail "set bottom-floating"
sleep 0.5
[ "$(tiled)" = "$off" ] || fail "bottom-floating: tiled panes '$(tiled)', want '$off'"
[ "$(status)" = "ST-%2 " ] || fail "bottom-floating: status '$(status)'"
[ "$(row %2)" -gt "$top" ] || fail "bottom-floating: row $(row %2) is not below $top"

# The floating pane has its own value.
$TMUX set -p -t %2 pane-border-status top || fail "set -p top"
sleep 0.5
[ "$(row %2)" = "$top" ] || fail "pane top: row '$(row %2)', want $top"
$TMUX set -p -t %2 pane-border-status off || fail "set -p off"
sleep 0.5
[ "$(status)" = "" ] || fail "pane off: status '$(status)'"
$TMUX set -pu -t %2 pane-border-status || fail "set -pu"
sleep 0.5
[ "$(status)" = "ST-%2 " ] || fail "pane unset: status '$(status)'"

# A value of top or bottom on the window is for all panes.
$TMUX set -g pane-border-status top || fail "set top"
sleep 0.5
[ "$(status)" = "ST-%0 ST-%2 ST-%1 " ] || fail "top: status '$(status)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
