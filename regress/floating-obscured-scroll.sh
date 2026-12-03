#!/bin/sh

# A tiled pane that scrolls while a floating pane (made with new-pane) covers a
# part of it must not scroll the floating pane too: the lines under the
# floating pane are redrawn on the visible cells only.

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

# The tiled pane fills the window; the floating pane is 20x10 at column 5, row
# 3 (inside its border) and shows F on 9 lines.
GO=$(mktemp -u)
trap "rm -f $GO" 0 1 15
$TMUX new -d -x80 -y24 -s main "while [ ! -f $GO ]; do sleep 0.1; done; seq 1 100; sleep 100" || exit 1
$TMUX set -g status off || exit 1
float 20 10 5 3 "yes FFFFFFFFFFFFFFFFFFFF | head -n 9; sleep 100" || fail "new-pane"
$TMUX select-pane -t 0
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Scroll the tiled pane.
touch $GO
sleep 2

# Rows 3 to 11 (0-based) of the screen show the floating pane in columns 5 to 24,
# after a 3 byte border character (awk counts bytes).
bad=$($TMUX2 capture-pane -p -t a | awk 'NR >= 4 && NR <= 12 && index($0, "FFFFFFFFFFFFFFFFFFFF") != 8 { n++ } END { print n + 0 }')
[ "$bad" = 0 ] || { $TMUX2 capture-pane -p -t a; fail "$bad lines of the floating pane were changed"; }

# The visible cells of the tiled pane scrolled: the last line of seq is at the bottom.
last=$($TMUX2 capture-pane -p -t a | awk 'NF { l = $0 } END { print l }')
[ "$last" = "100" ] || { $TMUX2 capture-pane -p -t a; fail "the tiled pane did not scroll (last line '$last')"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
