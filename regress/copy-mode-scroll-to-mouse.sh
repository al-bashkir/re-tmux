#!/bin/sh

# The scrollbar mouse keys page or scroll the pane in place when it is already
# in a mode, and enter copy mode otherwise. The slider drag uses the copy mode
# command scroll-to-mouse (the drag itself is in pane-scrollbars-mouse.sh).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send mouse events, as SGR sequences (column 40 is the scrollbar), to the
# client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 1; }

$TMUX new -d -x40 -y10 "seq 1 200; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -wg pane-scrollbars on || exit 1

for k in MouseDown1ScrollbarUp MouseDown1ScrollbarDown MouseDrag1ScrollbarSlider; do
	$TMUX list-keys -T root "$k" | grep -q 'pane_in_mode' || fail "binding of $k: $($TMUX list-keys -T root "$k")"
done
$TMUX list-keys -T root MouseDrag1ScrollbarSlider | grep -q 'scroll-to-mouse' || fail "slider binding"

$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
# Two clicks above the slider: the first enters copy mode, the second pages up
# in place.
mouse '\033[<0;40;1M\033[<0;40;1m'
[ "$($TMUX display -p '#{pane_in_mode} #{scroll_position}')" = "1 8" ] || fail "first click: $($TMUX display -p '#{pane_in_mode} #{scroll_position}')"
mouse '\033[<0;40;1M\033[<0;40;1m'
[ "$($TMUX display -p '#{pane_in_mode} #{scroll_position}')" = "1 16" ] || fail "second click: $($TMUX display -p '#{pane_in_mode} #{scroll_position}')"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
