#!/bin/sh

# The session-window-changed notification of a control client is queued and
# can run after the session has been destroyed (tmux 035447b08f, GitHub issue
# 5244): the session has no current window then, and the server must not use
# it. Here the window of a second session changes and the session is killed
# in the same command line.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 -s Y 'sleep 100' || exit 1
(sleep 3) | $TMUX -C attach -t Y >/dev/null 2>&1 &
sleep 1
$TMUX new-session -d -s X 'sleep 100' \; new-window -t X: 'sleep 100' \; select-window -t X:0 \; kill-session -t X || fail "command line"
sleep 1
$TMUX has-session -t Y 2>/dev/null || fail "the server stopped"

$TMUX kill-server 2>/dev/null
exit 0
