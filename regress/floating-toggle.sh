#!/bin/sh

# The prefix key @ and a click on the control at the right of the pane border
# status (MouseDown1Control7: [f] on a tiled pane, [t] on a floating pane)
# toggle a pane between floating and tiled. The default pane menu has Tile and
# Float items, and Swap Marked for any pane.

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
floating() { $TMUX list-panes -F '#{pane_floating_flag}' | tr '\n' ' '; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1

# The key bindings and the menu items.
$TMUX list-keys -T prefix '@' | grep -q 'if-shell -F "#{pane_floating_flag}" { join-pane } { break-pane -W }' ||
	fail "no @ binding: $($TMUX list-keys -T prefix '@')"
$TMUX list-keys -T root MouseDown1Control7 | grep -q 'if-shell -F -t = "#{pane_floating_flag}" { join-pane } { break-pane -W }' ||
	fail "no MouseDown1Control7 binding: $($TMUX list-keys -T root MouseDown1Control7)"
$TMUX list-keys -N | grep -q '^C-b @  *Toggle pane between floating and tiled$' || fail "no note of @"
menu=$($TMUX list-keys -T root MouseDown3Pane)
for item in "Tile" "Float" "Swap Marked"; do
	echo "$menu" | grep -qF "$item" || fail "no $item in the menu"
done
echo "$menu" | grep -qF '"#{?pane_marked_set,,-}Swap Marked" s { swap-pane }' || fail "Swap Marked has a condition"
echo "$menu" | grep -qF '"#{?#{#{pane_floating_flag}},Tile,}" t { join-pane }' || fail "no Tile item"
echo "$menu" | grep -qF '"#{?#{!:#{pane_floating_flag}},Float,}" f { break-pane -W }' || fail "no Float item"

# The default format has the control.
$TMUX set -g mouse on || exit 1
$TMUX set -g pane-border-status top || exit 1
$TMUX display -p '#{T:pane-border-format}' | grep -qF '[f]' || fail "no [f] in the border"
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
[ "$(floating)" = "0 " ] || fail "start: $(floating)"

# The key @ floats the pane and tiles it again.
$TMUX2 send-keys C-b @
sleep 1
[ "$(floating)" = "1 " ] || fail "@ did not float the pane: $(floating)"
$TMUX2 send-keys C-b @
sleep 1
[ "$(floating)" = "0 " ] || fail "@ did not tile the pane: $(floating)"

# A click on [f] floats the pane and a click on [t] tiles it. The controls
# are the last nine columns of the top border: [f] and [t] are in columns 32 to
# 34 of the window, and of the floating pane (20 wide, its text starts one
# column after the pane position) 16 to 18.
$TMUX select-pane -T x || exit 1
click 33 1
[ "$(floating)" = "1 " ] || fail "click on [f] did not float the pane: $(floating)"
set -- $($TMUX list-panes -F '#{pane_left} #{pane_top} #{pane_width}')
click $(($1 + $3 - 7)) $2
[ "$(floating)" = "0 " ] || fail "click on [t] did not tile the pane: $(floating)"

$TMUX display-message -p ok >/dev/null || fail "server stopped"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
