#!/bin/sh

# swap-pane swaps floating panes (made with new-pane) with each other and with
# tiled panes: the panes change cells. -U and -D are refused for a floating
# pane and skip floating panes for a tiled pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX new-pane -d -x 20 -y 10 -X 5 -Y 3 'sleep 100' || exit 1
$TMUX new-pane -d -x 22 -y 11 -X 30 -Y 3 'sleep 100' || exit 1

# %0 and %1 are tiled, %2 and %3 are floating.
geom() { $TMUX list-panes -f "#{==:#{pane_id},$1}" -F '#{pane_floating_flag} #{pane_left},#{pane_top} #{pane_width}x#{pane_height}'; }
g0=$(geom %0)
g1=$(geom %1)
g2=$(geom %2)
g3=$(geom %3)
[ "$($TMUX list-panes | wc -l)" -eq 4 ] || fail "start"
[ "${g2%% *}" = 1 ] && [ "${g0%% *}" = 0 ] || fail "start: $g0, $g2"
[ "$g2" != "$g3" ] || fail "start: same geometry $g2"

# Two floating panes swap cells.
$TMUX swap-pane -d -s %2 -t %3 || fail "swap of two floating panes"
[ "$(geom %2)" = "$g3" ] || fail "%2 after swap: $(geom %2), want $g3"
[ "$(geom %3)" = "$g2" ] || fail "%3 after swap: $(geom %3), want $g2"
$TMUX swap-pane -d -s %2 -t %3 || fail "swap back"
[ "$(geom %2)" = "$g2" ] || fail "%2 after swap back: $(geom %2), want $g2"

# A tiled and a floating pane swap cells, in both directions.
$TMUX swap-pane -d -s %0 -t %2 || fail "swap of a tiled and a floating pane"
[ "$(geom %0)" = "$g2" ] || fail "%0 after swap: $(geom %0), want $g2"
[ "$(geom %2)" = "$g0" ] || fail "%2 after swap: $(geom %2), want $g0"
$TMUX swap-pane -d -s %2 -t %0 || fail "swap of a floating and a tiled pane"
[ "$(geom %0)" = "$g0" ] || fail "%0 after swap back: $(geom %0), want $g0"
[ "$(geom %2)" = "$g2" ] || fail "%2 after swap back: $(geom %2), want $g2"

# -U and -D are refused for a floating pane.
out=$($TMUX swap-pane -D -t %2 2>&1) && fail "-D accepted for a floating pane"
[ "$out" = "cannot swap down on floating pane" ] || fail "-D floating: '$out'"
out=$($TMUX swap-pane -U -t %2 2>&1) && fail "-U accepted for a floating pane"
[ "$out" = "cannot swap up on floating pane" ] || fail "-U floating: '$out'"

# For a tiled pane they use the tiled panes only.
$TMUX swap-pane -d -D -t %0 || fail "-D on a tiled pane"
[ "$(geom %0)" = "$g1" ] || fail "%0 after -D: $(geom %0), want $g1"
[ "$(geom %1)" = "$g0" ] || fail "%1 after -D: $(geom %1), want $g0"
$TMUX swap-pane -d -U -t %0 || fail "-U on a tiled pane"
[ "$(geom %0)" = "$g0" ] || fail "%0 after -U: $(geom %0), want $g0"
[ "$(geom %2)" = "$g2" ] || fail "%2 after -U: $(geom %2), want $g2"

$TMUX display-message -p ok >/dev/null || fail "server stopped"
$TMUX kill-server 2>/dev/null
exit 0
