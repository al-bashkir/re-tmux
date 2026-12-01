#!/bin/sh

# new-pane -x and -y give the size with the border: a pane with borders is 2
# smaller (and -X -Y give the position of the border, so the pane is 1 more),
# unless pane-border-lines is none. A percentage may be more than 100 (up to
# 1000%). An invalid -B is an error before the pane is made.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
last() { $TMUX list-panes -F '#{pane_width}x#{pane_height}@#{pane_left},#{pane_top}' | tail -1; }
panes() { $TMUX list-panes | wc -l | tr -d ' '; }

$TMUX new -d -x80 -y24 cat || exit 1

# args: expected size and position of the new pane.
ok() {
	want=$1
	shift
	out=$($TMUX new-pane "$@" 2>&1) || fail "new-pane $*: $out"
	[ "$(last)" = "$want" ] || fail "new-pane $*: $(last), want $want"
	$TMUX kill-pane
}
# args: expected error text.
bad() {
	want=$1
	shift
	n=$(panes)
	out=$($TMUX new-pane "$@" 2>&1)
	[ "$out" = "$want" ] || fail "new-pane $*: '$out', want '$want'"
	[ "$(panes)" = "$n" ] || fail "new-pane $*: a pane was made"
}

ok 38x8@11,6 -x 40 -y 10 -X 10 -Y 5
ok 118x10@1,1 -x 150% -y 50% -X 0 -Y 0
ok 798x238@1,1 -x 1000% -y 1000% -X 0 -Y 0
ok 40x10@10,5 -x 40 -y 10 -X 10 -Y 5 -B none
ok 1x1@1,1 -x 3 -y 3 -X 0 -Y 0
ok 77x6@-9,1 -x 79 -X -10 -Y 0
ok 78x6@-77,1 -x 80 -X -78 -Y 0

bad "invalid width" -x 2 -y 10
bad "invalid width" -x 0
bad "invalid height" -x 10 -y 2
bad "position too large" -x 1001%
bad "pane-border-lines unknown value: bogus" -x 50 -B bogus
bad "pane-border-lines unknown value: bogus" -B bogus

# With pane-border-lines none in the window the size is the cell.
$TMUX set -w pane-border-lines none || fail "set pane-border-lines"
ok 40x10@10,5 -x 40 -y 10 -X 10 -Y 5
$TMUX set -wu pane-border-lines

$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped"
$TMUX kill-server 2>/dev/null
exit 0
