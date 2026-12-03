#!/bin/sh

# The default fill-character is a format (tmux 8862390c34 "Extend fill-character
# to allow inside and outside to be separate and use a different default"): an
# empty cell inside the window is a space with a background colour, a cell
# outside the window is the bullet (ACS ~) with no background.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"

TMP=$(mktemp)
trap "rm -f $TMP; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" \
	0 1 15

fail() {
	echo "$*" >&2
	exit 1
}

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

# The window is 28x8 in a client of 40x12; the only tiled pane is removed so
# the window has empty cells around the floating pane.
$TMUX2 new -d -x40 -y12 "sh -c 'printf base; exec sleep 100'" || exit 1
$TMUX2 set -g status off || exit 1
$TMUX2 set -g window-size manual || exit 1
$TMUX2 resizew -x28 -y8 || exit 1
$TMUX2 new-pane -x12 -y4 -X8 -Y2 "sh -c 'printf FLOAT; exec sleep 100'" || exit 1
tiled=$($TMUX2 list-panes -F '#{pane_floating_flag} #{pane_id}' | \
	awk '$1==0{print $2; exit}') || exit 1
$TMUX2 kill-pane -t "$tiled" || exit 1

$TMUX new -d -x40 -y12 || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX set -g default-terminal "tmux-256color" || exit 1
$TMUX send -l "$TMUX2 attach" || exit 1
$TMUX send Enter || exit 1
sleep 1

$TMUX capturep -pe >$TMP || exit 1

# Row 1 is empty inside the window for 28 cells, then outside.
row=$(sed -n '1p' $TMP)
case "$row" in
*"[48;"*) ;;
*) fail "inside fill has no background: $row" ;;
esac

# The row under the window is all outside: bullets and no background.
row=$(sed -n '9p' $TMP)
case "$row" in
*"[48;"*) fail "outside fill has a background: $row" ;;
esac
[ "$($TMUX capturep -p | sed -n '9p')" = \
    "$(printf '%s' '········································')" ] ||
	fail "outside fill is not the bullet"

exit 0
