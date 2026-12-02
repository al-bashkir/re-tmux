#!/bin/sh

# window_manual_width and window_manual_height are empty unless window-size is
# manual, and then they are the size set with resize-window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 0.3

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

out=$($TMUX display -p '[#{window_manual_width}][#{window_manual_height}]')
[ "$out" = "[][]" ] || fail "latest: $out"

$TMUX resize-window -x 50 -y 20 || fail "resize-window"
out=$($TMUX display -p '[#{window_manual_width}][#{window_manual_height}]')
[ "$out" = "[50][20]" ] || fail "manual: $out"
out=$($TMUX display -p '[#{window_width}][#{window_height}]')
[ "$out" = "[50][20]" ] || fail "size: $out"

# Another window is not changed.
$TMUX new-window -d 'sleep 100' || exit 1
out=$($TMUX display -p -t :1 '[#{window_manual_width}][#{window_manual_height}]')
[ "$out" = "[][]" ] || fail "other window: $out"

# Back to the size of the client.
$TMUX set -w -t :0 window-size latest || fail "set window-size"
out=$($TMUX display -p -t :0 '[#{window_manual_width}][#{window_manual_height}]')
[ "$out" = "[][]" ] || fail "latest again: $out"

# No window: the format is not set.
out=$($TMUX display -p -t : '#{?window_manual_width,set,unset}')
[ "$out" = unset ] || fail "no manual size: $out"

$TMUX kill-server 2>/dev/null
exit 0
