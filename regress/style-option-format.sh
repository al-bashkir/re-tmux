#!/bin/sh

# A style option that holds a format is expanded each time it is used, not
# parsed once as plain text. An outer server shows the colours that the client
# draws.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The status line (last row) of the outer pane, with escape sequences.
row() { $TMUX2 capture-pane -p -e -t0 | tail -1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status-style 'bg=#{?#{==:#{session_name},one},red,blue}' || exit 1
$TMUX rename-session one || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
row | grep -q '41m' || fail "red: $(row)"

# The same option, with a different result for the format.
$TMUX rename-session two || exit 1
sleep 1
row | grep -q '44m' || fail "blue: $(row)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
