#!/bin/sh

# With three panes side by side and the active pane in the middle, both the
# left and the right border of the active pane have the active border colour.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

LC_ALL=C.UTF-8 $TMUX new -d -x31 -y6 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -h cat || exit 1
$TMUX split-window -h cat || exit 1
$TMUX select-layout even-horizontal || exit 1
$TMUX select-pane -t 1 || exit 1
$TMUX set -g pane-active-border-style fg=red || exit 1
$TMUX set -g pane-border-style fg=blue || exit 1
$TMUX2 new -d -x31 -y6 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# A line of the outer screen, with the escape characters made visible. The
# borders are the only characters on it.
line=$($TMUX2 capture-pane -pe | sed -n 3p | cat -v)
red=$(echo "$line" | grep -o '\^\[\[31m' | wc -l)
blue=$(echo "$line" | grep -o '\^\[\[34m' | wc -l)
[ "$red" = 2 ] || fail "red borders: $red ($line)"
[ "$blue" = 0 ] || fail "blue borders: $blue ($line)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
