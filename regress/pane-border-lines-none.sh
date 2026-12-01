#!/bin/sh

# pane-border-lines none (tmux b86bd1fcd0): a floating pane with it has no
# border. Nothing is drawn around it, the cell of the pane is its text, a click
# next to it is for the pane below it, move-pane -P puts it at the window edge
# and resize-pane -x -y use the size as it is. A tiled pane with none (the
# option of the window) has borders of spaces.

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
$TMUX set -g mouse on || exit 1

$TMUX new-pane -d -B none -x 20 -y 6 -X 10 -Y 5 'echo FLOAT1; sleep 100' || fail "new-pane -B none"
$TMUX new-pane -d -x 20 -y 6 -X 40 -Y 14 'echo FLOAT3; sleep 100' || fail "new-pane"
[ "$($TMUX show -p -t %1 -v pane-border-lines)" = none ] || fail "%1: '$($TMUX show -p -t %1 -v pane-border-lines)'"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

count() { $TMUX2 capture-pane -p -t a | grep -c -F -e "$1"; }
rows() { $TMUX2 capture-pane -p -t a | grep -n "$1" | cut -d: -f1; }

# The pane with a border has a corner, the pane with none has not: the only top left corner is
# the one of FLOAT3 and no row of FLOAT1 has a line character.
[ -n "$(rows FLOAT1)" ] || fail "no text"
[ "$(count '┌')" = 1 ] || fail "top left corners: $(count '┌')"
[ "$(count '┘')" = 1 ] || fail "bottom right corners: $(count '┘')"
[ "$($TMUX2 capture-pane -p -t a | grep -F FLOAT1 | grep -c -F -e '│' -e '─')" = 0 ] || fail "FLOAT1 has line characters"
[ "$($TMUX2 capture-pane -p -t a | sed -n "$(rows FLOAT1)p" | cut -c1-10 | tr -d ' ')" = "" ] || fail "text before the pane"

# Mouse: click(COLUMN, ROW) in 0-based cells, with the left button.
click() { $TMUX2 send-keys -l "$(printf '\033[<0;%d;%dM\033[<0;%d;%dm' $(($1 + 1)) $(($2 + 1)) $(($1 + 1)) $(($2 + 1)))"; sleep 0.4; }
active() { $TMUX display -p '#{pane_id}'; }
click 60 2
[ "$(active)" = %0 ] || fail "click on the tiled pane: $(active)"
click 11 6
[ "$(active)" = %1 ] || fail "click inside the pane with no border: $(active)"
# The cells just outside it (left, right, top, bottom) belong to the tiled pane.
for pos in "9 7" "30 7" "15 4" "15 11"; do
	click 60 2
	click $pos
	[ "$(active)" = %0 ] || fail "click outside at $pos: $(active)"
done
# The cells just inside it do belong to it.
for pos in "10 5" "29 5" "10 10" "29 10"; do
	click 60 2
	click $pos
	[ "$(active)" = %1 ] || fail "click inside at $pos: $(active)"
done

# A pane with no border is at the edge with move-pane -P, and keeps its size with resize-pane.
$TMUX move-pane -t %1 -P top-left || fail "move-pane"
[ "$($TMUX list-panes -F '#{pane_id} #{pane_left},#{pane_top}' | grep '^%1 ')" = "%1 0,0" ] || fail "top-left: $($TMUX list-panes -F '#{pane_id} #{pane_left},#{pane_top}' | grep '^%1 ')"
$TMUX move-pane -t %1 -P bottom-right || fail "move-pane bottom-right"
[ "$($TMUX list-panes -F '#{pane_id} #{pane_left},#{pane_top}' | grep '^%1 ')" = "%1 60,18" ] || fail "bottom-right: $($TMUX list-panes -F '#{pane_id} #{pane_left},#{pane_top}' | grep '^%1 ')"
$TMUX resize-pane -t %1 -x 30 -y 8 || fail "resize-pane"
[ "$($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}' | grep '^%1 ')" = "%1 30x8" ] || fail "resize-pane: $($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}' | grep '^%1 ')"
# A pane with a border counts the border in the size.
$TMUX resize-pane -t %2 -x 30 -y 8 || fail "resize-pane %2"
[ "$($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}' | grep '^%2 ')" = "%2 28x6" ] || fail "resize-pane %2: $($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}' | grep '^%2 ')"

# pane-border-status of a pane with no border is off.
$TMUX set -g pane-border-status top-floating || fail "set pane-border-status"
$TMUX set -g pane-border-format 'ST-#{pane_id}' || fail "set pane-border-format"
sleep 0.5
[ "$($TMUX2 capture-pane -p -t a | grep -c 'ST-%1')" = 0 ] || fail "status line on the pane with no border"
[ "$($TMUX2 capture-pane -p -t a | grep -c 'ST-%2')" = 1 ] || fail "no status line on the pane with a border"
$TMUX set -g pane-border-status off

# The window value: tiled panes have borders of spaces (and a pane with a border keeps its own).
$TMUX kill-pane -t %2
$TMUX kill-pane -t %1
$TMUX split-window -d -h 'sleep 100' || fail "split-window"
$TMUX set -g pane-border-lines none || fail "set -g none"
[ "$($TMUX show -gv pane-border-lines)" = none ] || fail "show -g"
sleep 0.5
[ "$(count '│')" = 0 ] || fail "tiled border with none: $(count '│')"
[ "$(count '─')" = 0 ] || fail "tiled border with none (2): $(count '─')"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
