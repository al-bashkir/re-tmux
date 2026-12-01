#!/bin/sh

# The Activity Time line of the client info view (choose-client -i) uses the
# activity time of the client, not the time it was created (tmux 7afee45635 and
# ec481ac82a). A key sent a few seconds after the attach makes the two differ.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x100 -y40 -s main 'cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x100 -y40 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 4
# A key from the attached client is its activity.
$TMUX2 send-keys -t a x
sleep 1

$TMUX choose-client -i -t %0 || exit 1
sleep 1
attach=$($TMUX2 capture-pane -p -t a | grep 'Attach Time' | sed 's/.*(\(.*\)).*/\1/')
activity=$($TMUX2 capture-pane -p -t a | grep 'Activity Time' | sed 's/.*(\(.*\)).*/\1/')
[ -n "$attach" ] && [ -n "$activity" ] || fail "no time lines"
[ "$attach" != "$activity" ] || fail "attach and activity show the same time: $attach"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
