#!/bin/sh

# The default second ("P:") and third ("S:") status lines start under the
# status-left text: the width of status-left (cut to status-left-length) less
# the three columns of "P: ", not the length of the session name. The panes
# in the second line are separated by window-status-separator.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

LC_ALL=C.UTF-8 $TMUX new -d -s abc -x80 -y8 cat || exit 1
$TMUX new -d -s def cat || exit 1
$TMUX set -g status 3 || exit 1
$TMUX set -g status-left 'ABCDEFGH ' || exit 1
$TMUX set -g window-status-separator '|' || exit 1
$TMUX split-window -t abc: cat || exit 1

$TMUX2 new -d -x80 -y8 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t abc" || exit 1
sleep 1
screen=$($TMUX2 capture-pane -p)

# status-left is 9 columns wide: 6 columns, then "P: " or "S: ".
panes=$(echo "$screen" | tail -2 | head -1)
sessions=$(echo "$screen" | tail -1)
echo "$panes" | grep -q '^      P: 0:.*-|1:.*\*$' || fail "panes line: '$panes'"
echo "$sessions" | grep -q '^      S: abc\* def$' || fail "sessions line: '$sessions'"

# A longer status-left is cut at status-left-length (10), 7 columns.
$TMUX set -g status-left 'ABCDEFGHIJKLMNOP' || exit 1
sleep 0.5
screen=$($TMUX2 capture-pane -p)
panes=$(echo "$screen" | tail -2 | head -1)
sessions=$(echo "$screen" | tail -1)
echo "$panes" | grep -q '^       P: 0:' || fail "panes line (long): '$panes'"
echo "$sessions" | grep -q '^       S: abc\* def$' || fail "sessions line (long): '$sessions'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
