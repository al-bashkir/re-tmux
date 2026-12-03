#!/bin/sh

# A pane with a scrollbar that is partly covered by a floating pane scrolls: the
# scrollbar must be redrawn (the slider moves down). The pane is redrawn line by
# line because it is obscured, and 95afd7549c no longer redraws scrollbars with
# the borders, so the pane has to ask for the scrollbar itself. The scrollbar on
# the outer screen must be the same as on the screen of a client that attaches
# afterwards. Fails on tmux 3.8 on purpose: C 3.8 leaves the slider where it
# was until the pane is redrawn.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
PROBE="$TEST_TMUX -f/dev/null -Ltest4"
DIR=$(mktemp -d) || exit 1
GO=$DIR/go
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null
$PROBE kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX3 kill-server 2>/dev/null
	rm -rf "$DIR"
	exit 1
}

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

# The tiled pane scrolls when the client is attached. The floating pane covers
# the middle of it, so it is obscured.
$TMUX new -d -x60 -y12 -s main "while [ ! -f $GO ]; do sleep 0.1; done; seq 1 100; sleep 100" || exit 1
$TMUX set -g status off || fail "set status"
$TMUX set -g pane-scrollbars on || fail "set pane-scrollbars"
float 10 4 20 3 'sleep 100' || fail "new-pane"
$TMUX select-pane -t 0
$TMUX2 new -d -x60 -y12 -s a "env TERM=xterm-256color $TMUX attach" || fail "new outer"
sleep 1
touch $GO
sleep 1.5
$TMUX2 capture-pane -p -e >"$DIR/live" || fail "capture live"

$TMUX3 new -d -x60 -y12 -s b "env TERM=xterm-256color $TMUX attach" || fail "new outer 2"
sleep 1
$TMUX3 capture-pane -p -e >"$DIR/fresh" || fail "capture fresh"

# The last column is the scrollbar of the pane, a space: capture-pane leaves
# the colours that set it at the end of the line. Compare them row by row.
ESC=$(printf '\033')
bar() { sed -n "$2p" "$1" | grep -o -E "(${ESC}\[[0-9;]*m){2}\$"; }
[ -n "$(bar "$DIR/fresh" 1)" ] || fail "no scrollbar in row 1"
for i in 1 2 3 4 5 6 7 8 9 10 11 12; do
	l=$(bar "$DIR/live" $i)
	f=$(bar "$DIR/fresh" $i)
	[ "$l" = "$f" ] || fail "the scrollbar of row $i differs: live $(echo "$l" | cat -v) fresh $(echo "$f" | cat -v)"
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null
rm -rf "$DIR"
exit 0
