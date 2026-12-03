#!/bin/sh

# A session that joins a group whose windows do not have the index of its own
# first window has no current window after the windows are synchronized. The
# server must not stop (tmux 1995b5559d "Do not crash when synchronizing groups
# and there is no current window"); the new session gets the first window of the
# group as its current window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -s a -x80 -y24 'sleep 100' || exit 1
$TMUX move-window -s a:0 -t a:5 || fail "move-window"

$TMUX new -d -s b -t a || fail "new-session -t a"
$TMUX has-session 2>/dev/null || fail "server gone after new-session -t a"
[ "$($TMUX display-message -p -t b '#{window_index}')" = 5 ] ||
    fail "b: current window '$($TMUX display-message -p -t b '#{window_index}')', expected 5"

# A third session joins the group the same way.
$TMUX new -d -s c -t a || fail "new-session -t a (c)"
[ "$($TMUX display-message -p -t c '#{window_index}')" = 5 ] ||
    fail "c: current window '$($TMUX display-message -p -t c '#{window_index}')', expected 5"

$TMUX kill-server 2>/dev/null
exit 0
