#!/bin/sh

# display-panes keeps the text that is already on the first line of a pane:
# display-panes-format is drawn over it, and the cells that the format leaves
# empty show the text of the pane. This is tmux 5c0db5a293.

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

$TMUX new -d -x80 -y24 -s main 'printf "first line text\nsecond\n"; sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

panes
out=$($TMUX2 capture-pane -p -t a)
line=$(echo "$out" | sed -n 1p)
want="$(printf 'first line text%60s80x24' '')"
[ "$line" = "$want" ] || fail "row 1 is '$line', not '$want'"
line=$(echo "$out" | sed -n 2p)
[ "$line" = "second" ] || fail "row 2 is '$line', not 'second'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
