#!/bin/sh

# A floating pane that is larger than a tiled pane on every side (none of its
# edges falls inside the tiled pane) still covers that pane (tmux 395ea6687b,
# GitHub issue 5641): a scroll in the tiled pane must not draw over the
# floating pane. The tiled pane is a middle pane in a middle row, so it has
# other panes on all four sides and the floating pane can be larger.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

GO=$(mktemp -u)
trap "rm -f $GO" 0 1 15
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y20 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
# Three rows of panes; the middle row is short and has three panes.
$TMUX split-window -d -v -t main:0.0 'sleep 100' || fail "split 1"
$TMUX split-window -d -v -t main:0.1 'sleep 100' || fail "split 2"
$TMUX resize-pane -t main:0.0 -y 6 || fail "resize 1"
$TMUX resize-pane -t main:0.1 -y 4 || fail "resize 2"
$TMUX split-window -d -h -l 20 -t main:0.1 'sleep 100' || fail "split 3"
$TMUX split-window -d -h -l 20 -t main:0.1 'sleep 100' || fail "split 4"

# The covered pane is the one in the middle of the short row.
covered=$($TMUX list-panes -F '#{pane_left} #{pane_id}' -f '#{==:#{pane_top},7}' |
    sort -n | awk 'NR == 2 { print $2 }')
[ -n "$covered" ] || fail "no covered pane"
x=$($TMUX display -p -t "$covered" '#{pane_left}')
y=$($TMUX display -p -t "$covered" '#{pane_top}')
w=$($TMUX display -p -t "$covered" '#{pane_width}')
h=$($TMUX display -p -t "$covered" '#{pane_height}')

# Bigger than the covered pane on all four sides; the F lines fill it.
$TMUX new-pane -d -x $((w + 6)) -y $((h + 4)) -X $((x - 3)) -Y $((y - 2)) \
    "yes FFFFFFFFFFFFFFFFFFFFFFFFFFFFFF | head -n 8; sleep 100" || fail "new-pane"

# The covered pane waits, then scrolls a small region.
$TMUX respawn-pane -k -t "$covered" \
    "while [ ! -f $GO ]; do sleep 0.1; done; printf '\\033[1;2r\\033[2;1HCOVEREDCOVERED\\n'; sleep 100" ||
    fail "respawn-pane"

$TMUX2 new -d -x60 -y20 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
touch $GO
sleep 2

$TMUX capture-pane -p -t "$covered" | grep -q COVERED || fail "the covered pane did not get its text"
$TMUX2 capture-pane -p -t a | grep -q COVERED && { $TMUX2 capture-pane -p -t a; fail "the covered pane was drawn over the floating pane"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
