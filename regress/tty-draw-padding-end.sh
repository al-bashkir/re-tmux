#!/bin/sh

# A line drawn from the second half of a wide character (a popup covers the
# first half) must still draw the last character of the line: the end of the
# line does not move when the padding cell is cleared (tmux 3.7 54ae850322).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# One wide character, three letters and a Z in the last column on the first line
# (the line has 40 cells, so the Z is in the last cell of the line).
$TMUX new -d -x40 -y10 -s main "printf '\346\227\245abc\033[1;40HZ'; sleep 100" || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The popup covers only the first cell of the line (display-popup waits for the
# popup to close, so run it in the background).
$TMUX display-popup -c "$($TMUX list-clients -F '#{client_name}')" -B -E -x 0 -y 0 -w 1 -h 1 "sleep 100" &
sleep 1

# Draw the pane again around the popup.
$TMUX refresh-client -t "$($TMUX list-clients -F '#{client_name}')" || fail "refresh-client failed"
sleep 1

line=$($TMUX2 capture-pane -p -t a | head -n 1)
[ "$line" = "$(printf '  abc%34sZ' '')" ] || fail "the first line is '$line'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
