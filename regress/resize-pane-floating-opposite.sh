#!/bin/sh

# resize-pane on a floating pane with more than one of -L -R -U -D: only -L
# and -U move the top left corner. C 3.8 keeps the "opposite" flag of -U for -D
# (and of -L for -R), so `-U 2 -D 3` moves the top by 5; /usr/bin/tmux fails
# this script on purpose (differences.md).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -d -x 20 -y 8 -X 20 -Y 8 'sleep 100' || fail "new-pane"

geom() { $TMUX list-panes -F '#{pane_id} #{pane_width} #{pane_height} #{pane_left} #{pane_top}' | grep '^%1 ' | cut -d' ' -f2-; }

before=$(geom)
$TMUX resize-pane -t %1 -U 2 -D 3 || fail "-U 2 -D 3"
want=$(echo "$before" | awk '{print $1, $2 + 5, $3, $4 - 2}')
[ "$(geom)" = "$want" ] || fail "-U 2 -D 3: '$(geom)', want '$want'"

before=$(geom)
$TMUX resize-pane -t %1 -L 2 -R 3 || fail "-L 2 -R 3"
want=$(echo "$before" | awk '{print $1 + 5, $2, $3 - 2, $4}')
[ "$(geom)" = "$want" ] || fail "-L 2 -R 3: '$(geom)', want '$want'"

$TMUX kill-server 2>/dev/null
exit 0
