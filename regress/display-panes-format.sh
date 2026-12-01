#!/bin/sh

# display-panes draws the option display-panes-format on the first line of
# each pane, expanded for that pane. The default shows the size at the right.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# display-panes is an overlay that -b leaves at once (3.8 has no -b: it is a mode).
panes() {
	$TMUX display-panes -b -d 0 2>/dev/null || $TMUX display-panes -d 0 || fail "display-panes"
	sleep 1
}

$TMUX new -d -x80 -y24 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX splitw -d 'sleep 100' || exit 1
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The default: the size of the pane, at the right end of its first line.
panes
line=$($TMUX2 capture-pane -p -t a | sed -n 1p)
want="$(printf '%75s80x12' '')"
[ "$line" = "$want" ] || fail "default: row 1 is '$line', not '$want'"
$TMUX send-keys Escape
sleep 0.5

# A format with both sides, expanded for each pane.
$TMUX set -g display-panes-format '#[align=left]L #{pane_id}#[align=right]R' || exit 1
panes
out=$($TMUX2 capture-pane -p -t a)
line=$(echo "$out" | sed -n 1p)
want="$(printf 'L %%0%75sR' '')"
[ "$line" = "$want" ] || fail "custom: row 1 is '$line', not '$want'"
line=$(echo "$out" | sed -n 14p)
want="$(printf 'L %%1%75sR' '')"
[ "$line" = "$want" ] || fail "custom: row 14 is '$line', not '$want'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
