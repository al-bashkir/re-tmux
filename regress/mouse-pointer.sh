#!/bin/sh
# Fails on tmux 3.8 on purpose: it has no mouse-pointer option.

# With mouse-pointer on and a terminal with the pointer feature, the shape of
# the mouse pointer (OSC 22) is for what is under the mouse. It comes from
# pointer-shape, or copy-mode-pointer-shape over a pane in copy mode.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
. ./regress-common.inc
stop_server $TMUX
stop_server $TMUX2

OUT=$(mktemp) || exit 1
GO="$OUT.go"
BEL=$(printf '\007')
cleanup()
{
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -f "$OUT" "$GO"
}
fail()
{
	echo "$*" >&2
	cleanup
	exit 1
}

# The shapes that the terminal got, in order, one in brackets for each.
shapes() { tr '\033' '\n' <"$OUT" | sed -n "s/^]22;\([^$BEL]*\)$BEL.*/[\1]/p"; }
last() { shapes | tail -n 1; }
want() { wait_for_output "[$1]" last || fail "$2: got '$(last)', want '[$1]'"; }
# A mouse move with button code $1 to column $2, row $3 (from 0).
event() { $TMUX2 send-keys -l "$(printf '\033[<%s;%s;%sM' "$1" $(($2 + 1)) $(($3 + 1)))"; }
move() { event 35 "$1" "$2"; }
pane() { $TMUX display -p -t "$1" "$2"; }

attach()
{
	: >"$OUT"
	rm -f "$GO"
	stop_server $TMUX2
	$TMUX2 new -d -x80 -y24 \
		"until [ -f $GO ]; do sleep 0.05; done; exec env TERM=xterm-256color $TMUX attach" ||
		exit 1
	$TMUX2 pipe-pane -O "cat >>$OUT" || exit 1
	: >"$GO"
	wait_for_clients 1 $TMUX
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g mouse on \; set -g status-right '' || exit 1
$TMUX split-window -h 'sleep 100' || exit 1
$TMUX split-window -v 'sleep 100' || exit 1

# Off by default, and nothing without the feature.
[ "$($TMUX show -gv mouse-pointer)" = off ] || fail "default is not off"
[ "$($TMUX show -gwv copy-mode-pointer-shape)" = xterm ] || fail "copy default"
attach
$TMUX set -g mouse-pointer on || fail "no option mouse-pointer"
$TMUX refresh-client
move 5 5
$TMUX detach
wait_for_clients 0 $TMUX
[ -z "$(shapes)" ] || fail "no feature: $(shapes)"

$TMUX set -as terminal-features ',xterm*:pointer' || exit 1
attach
# All motion mode is on.
wait_until grep -aqF '?1003h' "$OUT" || fail "no all motion mode"

mid=$(pane 0.0 '#{pane_width}')
row=$(pane 0.2 '#{e|-:#{pane_top},1}')
move 5 5
want left_ptr "pane"
move "$mid" 2
want sb_h_double_arrow "border between left and right"
move 60 "$row"
want sb_v_double_arrow "border between top and bottom"
move 5 23
want left_ptr "status line"

# The pointer changes with the mode, with no move.
move 5 5
$TMUX copy-mode -t 0.0 || exit 1
want xterm "copy mode"
$TMUX send-keys -t 0.0 -X cancel
want left_ptr "copy mode left"

# A floating pane: the top border moves it, the others resize it.
$TMUX new-pane -d -x 20 -y 8 -X 30 -Y 5 'sleep 100' || fail "new-pane"
left=$($TMUX list-panes -F '#{pane_floating_flag} #{pane_left}' | sed -n 's/^1 //p')
top=$($TMUX list-panes -F '#{pane_floating_flag} #{pane_top}' | sed -n 's/^1 //p')
move $((left + 3)) $((top - 1))
want fleur "floating top border"
move $((left - 1)) $((top + 2))
want sb_h_double_arrow "floating left border"
move $((left + 3)) $((top + 2))
want left_ptr "floating pane"
event 43 $((left + 3)) $((top + 2))
want fleur "meta over floating pane"

# The formats that pointer-shape has.
$TMUX set -g pointer-shape \
	'#{mouse_location}_#{border_side}_#{mouse_shift}#{mouse_meta}#{mouse_ctrl}#{mouse_drag}' ||
	exit 1
move "$mid" 2
want Border_Right_0000 "formats of a border"
event 55 5 5
want Pane__1010 "shift and ctrl"
event 32 5 5
want Pane__0001 "drag"
event 0 5 5
$TMUX2 send-keys -l "$(printf '\033[<0;6;6m')"
move 5 23
want Status__0000 "status"

# The pointer rests on a scrollbar that hides: it is over the pane then.
$TMUX set -g pane-scrollbars auto-hide || exit 1
move $((mid - 1)) 1
move $((mid - 1)) 2
want ScrollbarSlider__0000 "scrollbar"
want Pane__0000 "scrollbar that is hidden"
$TMUX set -g pane-scrollbars off || exit 1

# Only letters, digits, - and _ go to the terminal.
$TMUX set -g pointer-shape 'a b' || exit 1
move 5 5
$TMUX set -g pointer-shape ok-1_x || exit 1
move 6 6
want ok-1_x "after a bad shape"
! shapes | grep -q ' ' || fail "bad shape was sent: $(shapes)"

# Off again, then detach: the terminal gets the empty shape.
$TMUX set -g mouse-pointer off || exit 1
want '' "option off"
$TMUX set -g mouse-pointer on || exit 1
move 7 7
want ok-1_x "on again"
$TMUX detach
wait_for_clients 0 $TMUX
want '' "detach"

cleanup
exit 0
