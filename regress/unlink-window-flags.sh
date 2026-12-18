#!/bin/sh

. ./regress-common.inc

# unlink-window and kill-window: the error for a window that has one link, -k,
# a window that is linked in two sessions, the renumbering with
# renumber-windows (also for kill-window -a), kill-window -a with one window,
# the error for -f without -a, and the end of a session that loses its only
# window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
stop_server $TMUX

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# Index and name of the windows of a session.
wins() { $TMUX list-windows -t "$1" -F '#{window_index}:#{window_name}#{?window_active,*,}' | tr '\n' ' '; }
# check WANT-ERROR WANT-WINDOWS SESSION COMMAND...
check() {
	werr=$1; wwins=$2; sess=$3; shift 3
	err=$($TMUX "$@" 2>&1)
	[ "$err" = "$werr" ] || fail "$*: error '$err' (wanted '$werr')"
	[ "$(wins $sess)" = "$wwins" ] || fail "$*: windows $(wins $sess) (wanted $wwins)"
}

# chk SESSION WANT-WINDOWS
chk() { [ "$(wins $1)" = "$2" ] || fail "windows of $1: $(wins $1) (wanted $2)"; }

$TMUX new -d -x80 -y24 -s a -n a0 'sleep 100' || exit 1
$TMUX neww -d -n a1 'sleep 100' || exit 1
$TMUX neww -d -n a2 'sleep 100' || exit 1
$TMUX new -d -x80 -y24 -s b -n b0 'sleep 100' || exit 1

# One link: unlink-window refuses, and -k kills the window.
check 'window only linked to one session' '0:a0* 1:a1 2:a2 ' a unlink-window -t a:1
check '' '0:a0* 2:a2 ' a unlink-window -k -t a:1
check '' '0:a0* ' a kill-window -t a:2

# Two links: unlink-window takes one link away; the window stays in b.
$TMUX link-window -d -s a:0 -t b:5 || fail "link-window"
chk b '0:b0* 5:a0 '
chk a '0:a0* '
$TMUX neww -d -t a: -n a3 'sleep 100' || exit 1
check '' '1:a3* ' a unlink-window -t a:0
chk b '0:b0* 5:a0 '
# Now the window has one link again.
check 'window only linked to one session' '0:b0* 5:a0 ' b unlink-window -t b:5
check '' '0:b0* ' b unlink-window -k -t b:5

# -f is only valid with -a; -a with one window does nothing.
check '-f only valid with -a' '1:a3* ' a kill-window -f 1 -t a:1
check '' '1:a3* ' a kill-window -a -t a:1
check '' '1:a3* ' a kill-window -a -f 0 -t a:1

# renumber-windows: kill-window and kill-window -a renumber.
$TMUX set -g renumber-windows on || exit 1
$TMUX neww -d -t a:5 -n a5 'sleep 100' || exit 1
$TMUX neww -d -t a:7 -n a7 'sleep 100' || exit 1
chk a '1:a3* 5:a5 7:a7 '
check '' '0:a3* 1:a7 ' a kill-window -t a:5
$TMUX neww -d -t a:9 -n a9 'sleep 100' || exit 1
chk a '0:a3* 1:a7 9:a9 '
check '' '0:a7* ' a kill-window -a -t a:1

# Without renumber-windows the indexes stay.
$TMUX set -g renumber-windows off || exit 1
$TMUX neww -d -t a:4 -n a4 'sleep 100' || exit 1
$TMUX neww -d -t a:6 -n a6 'sleep 100' || exit 1
check '' '0:a7* 6:a6 ' a kill-window -t a:4
check '' '6:a6* ' a kill-window -t a:0

# The last window of a session ends the session; the other session stays.
$TMUX kill-window -t a:6 || fail "kill-window of the last window"
$TMUX has-session -t a 2>/dev/null && fail "session a is still there"
$TMUX has-session -t b || fail "session b is gone"

$TMUX kill-server 2>/dev/null
exit 0
