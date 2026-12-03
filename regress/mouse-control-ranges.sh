#!/bin/sh

# The style range "control|N" (N is 0 to 9) makes a mouse key for the
# location ControlN, in the status line and in the pane border status line.
# The format mouse_status_range is "control" for the status line.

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
$TMUX set -g mouse on || exit 1

# The style parser takes 0 to 9 only.
$TMUX set -g status-left-style 'range=control|9' || fail "control|9 refused"
$TMUX set -g status-left-style 'range=control|10' 2>/dev/null && fail "control|10 accepted"
$TMUX set -g status-left-style 'range=control' 2>/dev/null && fail "control without a number accepted"
$TMUX set -g status-left-style 'range=control|x' 2>/dev/null && fail "control|x accepted"
$TMUX set -g status-left-style default || exit 1

# The keys can be bound and have the names of the locations.
for n in 0 1 2 3 4 5 6 7 8 9; do
	$TMUX bind -n MouseDown1Control$n set -g @hit control$n || exit 1
done
$TMUX bind -n WheelUpControl4 set -g @hit wheel4 || exit 1
$TMUX list-keys -T root | grep -q 'MouseDown1Control7 ' || fail "list-keys has no MouseDown1Control7"
$TMUX list-keys -T root | grep -q 'WheelUpControl4 ' || fail "list-keys has no WheelUpControl4"

# Ranges in the status line: A is 0 to 1, B is 4 to 5, C is 7 to 8.
$TMUX set -g status-left-length 20 || exit 1
$TMUX set -g status-left '#[range=control|3]AA#[norange]  #[range=control|5]BB#[norange]  #[range=control|0]CC#[norange]' || exit 1
$TMUX bind -n MouseDown3Control0 run-shell -b "$TEST_TMUX -Ltest set -g @range '#{mouse_status_range}'" || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The status line is the last row, 10. Columns are 1-based.
$TMUX set -g @hit none
click 2 10
[ "$($TMUX show -gv @hit)" = "control3" ] || fail "status control 3: $($TMUX show -gv @hit)"
click 6 10
[ "$($TMUX show -gv @hit)" = "control5" ] || fail "status control 5: $($TMUX show -gv @hit)"
click 9 10
[ "$($TMUX show -gv @hit)" = "control0" ] || fail "status control 0: $($TMUX show -gv @hit)"
# Not in a range: not a control.
$TMUX set -g @hit none
click 4 10
[ "$($TMUX show -gv @hit)" = "none" ] || fail "status outside: $($TMUX show -gv @hit)"
# The cell just after a range is not in it.
click 3 10
[ "$($TMUX show -gv @hit)" = "none" ] || fail "status after range: $($TMUX show -gv @hit)"
$TMUX2 send-keys -l "$(printf '\033[<2;9;10M\033[<2;9;10m')"
sleep 1
[ "$($TMUX show -gv @range)" = "control" ] || fail "mouse_status_range: '$($TMUX show -gv @range)'"

# Ranges in the border status line: they start two cells in.
$TMUX set -g status off || exit 1
$TMUX set -g pane-border-status top || exit 1
$TMUX set -g pane-border-format '#[range=control|2]XX#[norange] #[range=control|7]YY#[norange]' || exit 1
$TMUX split-window -v cat || exit 1
sleep 1
row=$($TMUX display -p -t:.0 '#{pane_top}')
$TMUX set -g @hit none
# Pane 0 has its status line on row $((row - 1)), which is the 1-based row $row.
click 3 "$row"
[ "$($TMUX show -gv @hit)" = "control2" ] || fail "border control 2: $($TMUX show -gv @hit)"
click 7 "$row"
[ "$($TMUX show -gv @hit)" = "control7" ] || fail "border control 7: $($TMUX show -gv @hit)"
# Past the ranges it is a plain border.
$TMUX bind -n MouseDown1Border set -g @hit border || exit 1
click 20 "$row"
[ "$($TMUX show -gv @hit)" = "border" ] || fail "border outside: $($TMUX show -gv @hit)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
