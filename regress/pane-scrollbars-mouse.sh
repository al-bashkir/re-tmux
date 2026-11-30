#!/bin/sh

# The mouse works on a pane scrollbar: a click above the slider pages up, a
# click below it pages down, and dragging the slider scrolls copy mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
state() { $TMUX display -p '#{pane_in_mode} #{scroll_position}'; }
# Send mouse events, as SGR sequences (column 40 is the scrollbar), to the
# client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 1; }

$TMUX new -d -x40 -y10 "seq 1 200; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
[ "$(state)" = "0 " ] || fail "start: $(state)"

# The slider is at the bottom: a click on the top row is above it.
mouse '\033[<0;40;1M\033[<0;40;1m'
[ "$(state)" = "1 8" ] || fail "click above slider: $(state)"

# Drag the slider (now on the bottom row) up to the middle.
mouse '\033[<0;40;10M\033[<32;40;7M\033[<32;40;5M\033[<0;40;5m'
[ "$($TMUX display -p '#{scroll_position}')" -gt 8 ] || fail "drag slider: $(state)"

# The slider is now above the bottom row: a click on the bottom row pages down.
before=$($TMUX display -p '#{scroll_position}')
mouse '\033[<0;40;10M\033[<0;40;10m'
[ "$($TMUX display -p '#{scroll_position}')" -lt "$before" ] || fail "click below slider: $(state)"

# With width=2,pad=1 the scrollbar is columns 39 and 40; column 38 is the pad.
$TMUX send-keys -X cancel
$TMUX set -wg pane-scrollbars-style 'bg=black,fg=white,width=2,pad=1' || fail "set style"
mouse '\033[<0;38;1M\033[<0;38;1m'
[ "$(state)" = "0 " ] || fail "click on pad: $(state)"
mouse '\033[<0;39;1M\033[<0;39;1m'
[ "$(state)" = "1 8" ] || fail "click on wide scrollbar: $(state)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
