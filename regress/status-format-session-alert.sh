#!/bin/sh

# The alert of a session in the third status line ("S:") is quoted. An activity
# alert is a "#": it is shown as text and does not turn the style that follows
# it into text.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

LC_ALL=C.UTF-8 $TMUX new -d -s abc -x80 -y8 cat || exit 1
$TMUX new -d -s def cat || exit 1
$TMUX new-window -d -t def: cat || exit 1
$TMUX setw -g monitor-activity on || exit 1
$TMUX set -g status 3 || exit 1

$TMUX2 new -d -x80 -y8 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t abc" || exit 1
sleep 1

# Output in the window that is not the current one of def is an activity alert.
$TMUX send-keys -t def:1 x Enter || exit 1
sleep 1
[ "$($TMUX display -p -t def: '#{session_alert}')" = '#' ] ||
	fail "session_alert: '$($TMUX display -p -t def: '#{session_alert}')'"
$TMUX refresh-client -S || exit 1
sleep 0.5

sessions=$($TMUX2 capture-pane -p | tail -1)
echo "$sessions" | grep -q 'S: abc\* def#$' || fail "sessions line: '$sessions'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
