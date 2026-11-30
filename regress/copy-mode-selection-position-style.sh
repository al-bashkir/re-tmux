#!/bin/sh

# copy-mode-selection-style and copy-mode-position-style set the style of the
# selection and of the position indicator in copy mode. Both default to
# mode-style. An outer server shows the colours that the client draws.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The first row of the outer pane, with escape sequences.
row() { $TMUX2 capture-pane -p -e -t0 | head -1; }

$TMUX new -d -x40 -y10 "printf 'hello world\n'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mode-style 'bg=red,fg=white' || exit 1
[ "$($TMUX show -gwv copy-mode-selection-style)" = '#{E:mode-style}' ] || fail "default"
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line
$TMUX send-keys -X begin-selection
$TMUX send-keys -X -N 4 cursor-right
sleep 1
# Both styles are mode-style: the selection and the indicator are red.
row | grep -q '41mhell' || fail "default selection: $(row)"
row | grep -q '41m\[0/0\]' || fail "default position: $(row)"

# A style is used when the selection or the line is drawn next.
$TMUX set -wg copy-mode-selection-style 'bg=blue' || exit 1
$TMUX send-keys -X cursor-left
sleep 1
row | grep -q '44mhel' || fail "selection style: $(row)"

$TMUX set -wg copy-mode-position-style 'bg=green' || exit 1
$TMUX send-keys -X cursor-right
sleep 1
row | grep -q '42m\[0/0\]' || fail "position style: $(row)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
