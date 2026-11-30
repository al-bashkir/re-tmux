#!/bin/sh

# The pane-border-lines value "spaces" draws pane borders with space
# characters.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

LC_ALL=C.UTF-8 $TMUX new -d -x21 -y6 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -h cat || exit 1
$TMUX2 new -d -x21 -y6 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# A line of the outer screen: the border is the only character on it.
border() { $TMUX2 capture-pane -p | sed -n 3p; }

[ -n "$(border | tr -d ' ')" ] || fail "single: '$(border)'"
$TMUX set -g pane-border-lines spaces || fail "set spaces"
[ "$($TMUX show -gv pane-border-lines)" = spaces ] || fail "value"
sleep 0.5
[ -z "$(border | tr -d ' ')" ] || fail "spaces: '$(border)'"

$TMUX set -g pane-border-lines single || fail "set single"
sleep 0.5
[ -n "$(border | tr -d ' ')" ] || fail "single again: '$(border)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
