#!/bin/sh

# new-pane -O makes a modal pane (tmux d98635e1bd, edefce8eb5): a floating pane,
# one for each window, that takes the active place and keeps it. The other panes
# cannot be selected, swapped, joined or broken out while it exists, and the mouse
# is ignored outside it. When it is closed the pane that was active comes back.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"

cleanup()
{
	$TMUX kill-server >/dev/null 2>&1
	$TMUX2 kill-server >/dev/null 2>&1
}
fail()
{
	echo "$*" >&2
	cleanup
	exit 1
}
must_equal()
{
	got=$1
	want=$2
	what=$3
	[ "$got" = "$want" ] || fail "$what: got '$got', expected '$want'"
}

# click COL ROW: an SGR press and release of button 1 at 1-based COL,ROW in the
# outer pane that holds the inner client.
click()
{
	seq=$(printf '\033[<0;%s;%sM' "$1" "$2")
	$TMUX2 send-keys -t "$OUTER" -l "$seq" 2>/dev/null
	sleep 0.2
	seq=$(printf '\033[<0;%s;%sm' "$1" "$2")
	$TMUX2 send-keys -t "$OUTER" -l "$seq" 2>/dev/null
	sleep 0.5
}

# meta_drag COL ROW COL ROW: an SGR drag of button 1 with the meta key, from the
# first to the second position (1-based) in the outer pane.
meta_drag()
{
	seq=$(printf '\033[<8;%s;%sM' "$1" "$2")
	$TMUX2 send-keys -t "$OUTER" -l "$seq" 2>/dev/null
	sleep 0.2
	seq=$(printf '\033[<40;%s;%sM' "$3" "$4")
	$TMUX2 send-keys -t "$OUTER" -l "$seq" 2>/dev/null
	sleep 0.2
	seq=$(printf '\033[<8;%s;%sm' "$3" "$4")
	$TMUX2 send-keys -t "$OUTER" -l "$seq" 2>/dev/null
	sleep 1
}

cleanup

$TMUX new-session -d -s inner -x 80 -y 24 'sleep 100' || exit 1
$TMUX set -g mouse on
$TMUX set -g default-command 'sleep 100'
$TMUX split-window -d -h || fail "split-window failed"
$TMUX2 new-session -d -x 80 -y 24 "$TMUX attach -t inner" || exit 1
sleep 1
OUTER=$($TMUX2 list-panes -F '#{pane_id}' | head -1)
[ -n "$OUTER" ] || fail "No outer pane."

must_equal "$($TMUX display-message -p '#{window_modal_pane}')" "" "no modal pane yet"

# A modal pane is floating and active.
$TMUX new-pane -O -x 20 -y 5 -X 30 -Y 8 || fail "new-pane -O failed"
must_equal "$($TMUX display-message -p '#{window_modal_pane}')" "%2" \
	"window_modal_pane"
must_equal "$($TMUX list-panes -F '#{pane_id}:#{pane_modal_flag}' | tr '\n' ' ')" \
	"%0:0 %1:0 %2:1 " "pane_modal_flag"
must_equal "$($TMUX display-message -p '#{pane_id}')" "%2" "active pane"
must_equal "$($TMUX display-message -p -t %2 '#{pane_floating_flag}')" "1" \
	"the modal pane is floating"
case "$($TMUX display-message -p -t %2 '#{pane_flags}')" in
*O*) ;;
*) fail "no O in the flags of the modal pane" ;;
esac
case "$($TMUX display-message -p -t %0 '#{pane_flags}')" in
*O*) fail "O in the flags of another pane" ;;
esac
case "$($TMUX display-message -p '#{window_flags}')" in
*O*) ;;
*) fail "no O in the window flags" ;;
esac

# Only one modal pane, and it must be floating.
must_equal "$($TMUX new-pane -O 2>&1)" "window already has a modal pane" \
	"second modal pane"
must_equal "$($TMUX list-panes | wc -l | tr -d ' ')" "3" "panes after the error"

# The other panes cannot be selected.
$TMUX select-pane -t %0
must_equal "$($TMUX display-message -p '#{pane_id}')" "%2" "select-pane"

# The commands that move panes refuse the modal pane.
must_equal "$($TMUX break-pane -d -s %2 2>&1)" "pane is modal" "break-pane"
must_equal "$($TMUX swap-pane -s %2 -t %0 2>&1)" "pane is modal" "swap-pane"
must_equal "$($TMUX swap-pane -s %0 -t %2 2>&1)" "pane is modal" "swap-pane target"
must_equal "$($TMUX join-pane -s %2 -t %0 2>&1)" "pane is modal" "join-pane"
must_equal "$($TMUX join-pane -s %0 -t %2 2>&1)" "pane is modal" "join-pane target"
must_equal "$($TMUX list-panes -F '#{pane_id}' | tr '\n' ' ')" "%0 %1 %2 " \
	"panes after the errors"

# The mouse does nothing outside the modal pane and works inside it.
$TMUX bind -n MouseDown1Pane set -g @click yes
click 70 3
must_equal "$($TMUX show-options -gqv @click)" "" "click outside the modal pane"
must_equal "$($TMUX display-message -p '#{pane_id}')" "%2" \
	"active pane after the click"
left=$($TMUX display-message -p -t %2 '#{pane_left}')
top=$($TMUX display-message -p -t %2 '#{pane_top}')
click $((left + 2)) $((top + 2))
must_equal "$($TMUX show-options -gqv @click)" "yes" "click inside the modal pane"

# Closing the modal pane gives the active place back.
$TMUX kill-pane -t %2 || fail "kill-pane failed"
must_equal "$($TMUX display-message -p '#{window_modal_pane}')" "" \
	"modal pane after kill-pane"
must_equal "$($TMUX display-message -p '#{pane_id}')" "%0" \
	"active pane after kill-pane"
case "$($TMUX display-message -p '#{window_flags}')" in
*O*) fail "O in the window flags after kill-pane" ;;
esac
$TMUX select-pane -t %1
must_equal "$($TMUX display-message -p '#{pane_id}')" "%1" "select-pane after"

# A modal pane started from the second pane is active and gives that pane back.
$TMUX new-pane -O 'sleep 100' || fail "second new-pane -O failed"
$TMUX kill-pane -t "$($TMUX display-message -p '#{window_modal_pane}')" ||
	fail "kill-pane failed"
must_equal "$($TMUX display-message -p '#{pane_id}')" "%1" \
	"active pane after the second modal pane"

# It must be floating.
must_equal "$($TMUX new-pane -L -O 2>&1)" "modal pane must be floating" \
	"modal tiled pane"
must_equal "$($TMUX list-panes | wc -l | tr -d ' ')" "2" "panes after -L -O"

# new-pane -K (tmux b28b1b7b9a) does nothing without -O.
ignored=$($TMUX new-pane -KdPF '#{pane_id}' -t %0 'cat') ||
	fail "new-pane -K without -O failed"
$TMUX kill-pane -t "$ignored" || fail "kill-pane of the -K pane failed"

# A modal pane made with -OK gets every key: the prefix and the root table are
# not looked at, and a drag with the meta key still moves the pane.
$TMUX set -g @modal-prefix no
$TMUX set -g @modal-root no
$TMUX bind -n z set -g @modal-root yes
modal=$($TMUX new-pane -OKPF '#{pane_id}' -t %0 -x 20 -y 5 -X 20 -Y 10 'cat') ||
	fail "new-pane -OK failed"
sleep 1
$TMUX2 send-keys -t "$OUTER" C-b x z Enter
sleep 1
must_equal "$($TMUX show -gv @modal-prefix)" "no" "prefix in a capturing modal pane"
must_equal "$($TMUX show -gv @modal-root)" "no" "root key in a capturing modal pane"
case "$($TMUX capture-pane -pt "$modal")" in
*xz*) ;;
*) fail "keys did not reach the key-capturing modal pane" ;;
esac
left=$($TMUX display-message -p -t "$modal" '#{pane_left}')
top=$($TMUX display-message -p -t "$modal" '#{pane_top}')
meta_drag $((left + 2)) $((top + 2)) $((left + 7)) $((top + 4))
new_left=$($TMUX display-message -p -t "$modal" '#{pane_left}')
new_top=$($TMUX display-message -p -t "$modal" '#{pane_top}')
[ "$new_left" -gt "$left" ] || [ "$new_top" -gt "$top" ] ||
	fail "key-capturing modal pane did not move"
$TMUX kill-pane -t "$modal" || fail "kill-pane of the -OK pane failed"

# Without -K the keys go to the prefix and the root table as before.
modal=$($TMUX new-pane -OPF '#{pane_id}' -t %0 -x 20 -y 5 -X 20 -Y 10 'cat') ||
	fail "new-pane -O failed"
sleep 1
$TMUX2 send-keys -t "$OUTER" z
sleep 1
must_equal "$($TMUX show -gv @modal-root)" "yes" "root key in a modal pane"
$TMUX kill-pane -t "$modal" || fail "kill-pane of the -O pane failed"

cleanup
exit 0
