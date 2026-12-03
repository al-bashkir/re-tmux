#!/bin/sh

# The border of a floating pane (made with new-pane) goes around the scrollbar
# too, on the right and on the left: the top and bottom lines have no gap.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
PROBE="$TEST_TMUX -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$PROBE kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The cell of a floating pane has the border inside it in tmux 3.8 (b=1) and
# has not here (b=0): a probe pane tells which. float W H L T COMMAND makes a
# floating pane that is W by H at column L, row T inside its border.
$PROBE new -d -x80 -y24 'sleep 100' || exit 1
$PROBE new-pane -d -x 20 -y 10 -X 5 -Y 3 'sleep 100' || exit 1
b=0
[ "$($PROBE list-panes -F '#{pane_width}' | tail -n 1)" = 18 ] && b=1
$PROBE kill-server
float() {
	w=$1 h=$2 l=$3 t=$4
	shift 4
	$TMUX new-pane -d -x $((w + 2 * b)) -y $((h + 2 * b)) -X $((l - b)) -Y $((t - b)) "$@"
}

for pos in right left; do
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	sleep 0.3
	$TMUX new -d -x40 -y12 'sleep 100' || exit 1
	$TMUX set -g status off || exit 1
	$TMUX set -g pane-scrollbars on || exit 1
	$TMUX set -g pane-scrollbars-position $pos || exit 1
	$TMUX set -g pane-scrollbars-style 'width=3,pad=1' || exit 1
	float 16 4 10 3 'seq 1 50; sleep 100' || fail "new-pane"
	$TMUX2 new -d -x40 -y12 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX attach" || exit 1
	sleep 1.2
	$TMUX2 capture-pane -p >$$.out
	# The top and bottom lines of the box: a corner, dashes, a corner.
	top=$(grep '┌' $$.out)
	bottom=$(grep '└' $$.out)
	rm -f $$.out
	case "$top" in
	*┌─*─┐*) ;;
	*) fail "$pos: the top line is '$top'" ;;
	esac
	# No gap: the characters between the corners are all dashes.
	t=${top#*┌}
	t=${t%%┐*}
	u=$(printf %s "$t" | tr -d '─')
	[ -z "$u" ] || fail "$pos: the top line has a gap: '$top'"
	d=${bottom#*└}
	d=${d%%┘*}
	u=$(printf %s "$d" | tr -d '─')
	[ -z "$u" ] || fail "$pos: the bottom line has a gap: '$bottom'"
	# The scrollbar and its padding are inside the box: 4 more columns than the pane.
	[ "$(printf %s "$t" | wc -m)" -ge 20 ] || fail "$pos: the top line is too short: '$top'"
	[ "$(printf %s "$t" | wc -m)" = "$(printf %s "$d" | wc -m)" ] ||
		fail "$pos: the top line '$top' and the bottom line '$bottom' differ in width"
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
