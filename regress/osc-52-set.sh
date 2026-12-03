#!/bin/sh

# A pane sets the clipboard with OSC 52 (set-clipboard on) and a paste buffer
# is made from the base64 text, which has digits, and padding.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g set-clipboard on || exit 1
# b3V0ZXJkYXRh is outerdata, TWE= is Ma.
$TMUX respawn-pane -k "printf '\\033]52;c;b3V0ZXJkYXRh\\007'; sleep 100" || exit 1
sleep 1
[ "$($TMUX show-buffer)" = outerdata ] || fail "digits: '$($TMUX show-buffer 2>&1)'"
$TMUX delete-buffer || exit 1
$TMUX respawn-pane -k "printf '\\033]52;c;TWE=\\007'; sleep 100" || exit 1
sleep 1
[ "$($TMUX show-buffer)" = Ma ] || fail "padding: '$($TMUX show-buffer 2>&1)'"

$TMUX kill-server 2>/dev/null
exit 0
