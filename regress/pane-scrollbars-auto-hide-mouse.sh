#!/bin/sh

# The mouse works on an auto-hide scrollbar only while it is shown: a click on
# the hidden scrollbar is a click on the pane. Moving the pointer over the
# scrollbar shows it, and then a click below the slider pages down.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
pos() { $TMUX display -p '#{scroll_position}'; }
# Send mouse events, as SGR sequences (column 40 is the scrollbar), to the
# client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 0.5; }

$TMUX new -d -x40 -y10 "seq 1 200; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -wg pane-scrollbars auto-hide || exit 1
$TMUX set -wg pane-scrollbars-timeout 2000 || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The pane keeps its width, and the scrollbar is shown by the movement to the top.
[ "$($TMUX display -p '#{pane_width}')" = 40 ] || fail "pane width changed"
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
top=$(pos)
[ "$top" -gt 100 ] || fail "history-top: $top"

# The slider is at the top: a click on the bottom row pages down.
mouse '\033[<0;40;10M\033[<0;40;10m'
down=$(pos)
[ "$down" -lt "$top" ] || fail "click below the slider: $down (was $top)"

# After the timeout the scrollbar is hidden: the same click does not page.
sleep 3
mouse '\033[<0;40;10M\033[<0;40;10m'
[ "$(pos)" = "$down" ] || fail "click on the hidden scrollbar: $(pos) (was $down)"

# The pointer over the scrollbar shows it again: the click pages down.
mouse '\033[<35;40;5M'
mouse '\033[<0;40;10M\033[<0;40;10m'
[ "$(pos)" -lt "$down" ] || fail "click after the pointer moved over it: $(pos) (was $down)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
