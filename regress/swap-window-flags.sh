#!/bin/sh

. ./regress-common.inc

# swap-window: the error for sessions of one group, two links of one window
# (nothing to swap), -d (the current window keeps its window), the marked
# pane (the mark follows the window), and the swap between two sessions.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
stop_server $TMUX

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# Index and name of the windows of a session.
wins() { $TMUX list-windows -t "$1" -F '#{window_index}:#{window_name}#{?window_active,*,}' | tr '\n' ' '; }
# chk SESSION WANT-WINDOWS
chk() { [ "$(wins $1)" = "$2" ] || fail "windows of $1: $(wins $1) (wanted $2)"; }
# check WANT-ERROR COMMAND...
check() {
	werr=$1; shift
	err=$($TMUX "$@" 2>&1)
	[ "$err" = "$werr" ] || fail "$*: error '$err' (wanted '$werr')"
}

$TMUX new -d -x80 -y24 -s a -n a0 'sleep 100' || exit 1
$TMUX neww -d -t a:1 -n a1 'sleep 100' || exit 1
$TMUX neww -d -t a:2 -n a2 'sleep 100' || exit 1
$TMUX new -d -x80 -y24 -s b -n b0 'sleep 100' || exit 1
$TMUX neww -d -t b:1 -n b1 'sleep 100' || exit 1

# Without -d each index keeps its place: the current index is 0 before and
# after, and now shows the other window.
check '' swap-window -s a:0 -t a:2
chk a '0:a2* 1:a1 2:a0 '
# With -d the current window follows its window.
check '' swap-window -d -s a:0 -t a:1
chk a '0:a1 1:a2* 2:a0 '
check '' swap-window -d -s a:1 -t a:2
chk a '0:a1 1:a0 2:a2* '
# Source and target are the same window: nothing happens.
check '' swap-window -s a:1 -t a:1
chk a '0:a1 1:a0 2:a2* '

# Two links of one window in a session: the swap does nothing.
$TMUX link-window -d -s a:1 -t a:5 || fail "link-window"
check '' swap-window -s a:1 -t a:5
chk a '0:a1 1:a0 2:a2* 5:a0 '
$TMUX unlink-window -t a:5 || fail "unlink-window"

# Between two sessions, with -d: each session keeps its current window.
$TMUX select-window -t a:1 || exit 1
check '' swap-window -d -s a:1 -t b:0
chk a '0:a1 1:b0* 2:a2 '
chk b '0:a0* 1:b1 '

# The marked pane is the default source, and the mark follows its window.
$TMUX select-pane -m -t a:2 || exit 1
[ "$($TMUX display-message -p -t a:2 '#{pane_marked}#{pane_marked_set}')" = 11 ] || fail "mark not set"
check '' swap-window -t a:0
chk a '0:a2 1:b0* 2:a1 '
[ "$($TMUX display-message -p -t a:0 '#{pane_marked}#{pane_marked_set}')" = 11 ] ||
	fail "mark after swap: $($TMUX display-message -p -t a:0 '#{pane_marked}#{pane_marked_set}')"
check '' swap-window -t b:1
chk a '0:b1 1:b0* 2:a1 '
chk b '0:a0* 1:a2 '
# The mark keeps its session, so a window that goes to another session loses it.
[ "$($TMUX display-message -p -t b:1 '#{pane_marked}#{pane_marked_set}')" = 00 ] ||
	fail "mark after swap between sessions: $($TMUX display-message -p -t b:1 '#{pane_marked}#{pane_marked_set}')"

# Sessions of one group cannot swap windows with each other.
$TMUX new -d -x80 -y24 -s g1 -n g 'sleep 100' || exit 1
$TMUX new -d -t g1 -s g2 || exit 1
$TMUX neww -d -t g1: -n g3 'sleep 100' || exit 1
check "can't move window, sessions are grouped" swap-window -s g1:0 -t g2:1
# In one session of the group it works.
check '' swap-window -s g1:0 -t g1:1
chk g1 '0:g3* 1:g '

$TMUX kill-server 2>/dev/null
exit 0
