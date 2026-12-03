#!/bin/sh

# The style of a menu and of a popup is evaluated again when they are drawn, so
# a change of menu-style or popup-style shows in a menu or popup that is open.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# line N: line N of the screen of the client, with its attributes.
line() { $TMUX2 capture-pane -pe | sed -n "$1p"; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off
$TMUX set -wg menu-style 'bg=red'
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The second item is not selected so it uses menu-style.
$TMUX display-menu -x0 -y0 'item one' a true 'item two' b true >/dev/null 2>&1 &
sleep 1
line 3 | grep -q '41m' || fail "menu red: $(line 3 | od -c | head -3)"
$TMUX set -wg menu-style 'bg=blue'
$TMUX refresh-client
sleep 1
line 3 | grep -q '44m' || fail "menu blue: $(line 3 | od -c | head -3)"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off
$TMUX set -wg popup-style 'bg=red'
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX display-popup -B -x0 -y0 -w20 -h5 -E 'echo hello; sleep 100' >/dev/null 2>&1 &
sleep 1
line 1 | grep -q '41m' || fail "popup red: $(line 1 | od -c | head -3)"
$TMUX set -wg popup-style 'bg=blue'
$TMUX refresh-client
sleep 1
line 1 | grep -q '44m' || fail "popup blue: $(line 1 | od -c | head -3)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
