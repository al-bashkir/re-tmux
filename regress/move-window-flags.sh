#!/bin/sh

. ./regress-common.inc

# move-window and link-window with -r, -a, -b and -d: the renumbering of a
# session, the room that -a and -b make at an index, the window that is
# current after the command, the error for a target that is not there, and
# the renumbering of the source session (renumber-windows: not done when -s
# is given).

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
# check WANT-ERROR SESSION WANT-WINDOWS COMMAND...
check() {
	werr=$1; sess=$2; wwins=$3; shift 3
	err=$($TMUX "$@" 2>&1)
	[ "$err" = "$werr" ] || fail "$*: error '$err' (wanted '$werr')"
	[ "$(wins $sess)" = "$wwins" ] || fail "$*: windows of $sess $(wins $sess) (wanted $wwins)"
}

$TMUX new -d -x80 -y24 -s a -n a0 'sleep 100' || exit 1
$TMUX neww -d -t a:3 -n a3 'sleep 100' || exit 1
$TMUX neww -d -t a:5 -n a5 'sleep 100' || exit 1
$TMUX neww -d -t a:6 -n a6 'sleep 100' || exit 1
$TMUX new -d -x80 -y24 -s b -n b0 'sleep 100' || exit 1
$TMUX neww -d -t b:1 -n b1 'sleep 100' || exit 1
$TMUX neww -d -t b:2 -n b2 'sleep 100' || exit 1

# -r renumbers one session and nothing else; the current window stays.
check '' a '0:a0* 1:a3 2:a5 3:a6 ' move-window -r -t a
check '' b '0:b0* 1:b1 2:b2 ' move-window -r -t b:
# The target of -r is searched for quietly: nothing is printed and nothing moves.
check '' a '0:a0* 1:a3 2:a5 3:a6 ' move-window -r -t nosuch

# -a and -b make room at the index of the target window; the new window is
# selected unless -d is given.
check '' b '0:b0 1:b1 2:a0* 3:b2 ' move-window -a -s a:0 -t b:1
chk a '1:a3 2:a5 3:a6* '
check '' b '0:b0 1:a3* 2:b1 3:a0 4:b2 ' move-window -b -s a:1 -t b:1
chk a '2:a5 3:a6* '
check '' b '0:b0 1:a3* 2:b1 3:a0 4:b2 5:a5 ' move-window -a -d -s a:2 -t b:4
chk a '3:a6* '
# -a with no window in the target: the room is made after the current window.
check '' b '0:b0 1:a3 2:a6* 3:b1 4:a0 5:b2 6:a5 ' link-window -a -s a:3 -t b:
chk a '3:a6* '

# link-window with -b and -d: the window shows in both sessions, and the
# current window of the target session stays.
check '' a '3:b2 4:a6* ' link-window -d -b -s b:5 -t a:3
[ "$($TMUX display-message -p -t a:3 '#{window_linked_sessions}')" = 2 ] || fail "b2 is not linked"

# renumber-windows: the source session is renumbered, but not when -s is given.
# Without -s the source is the current window of the most recent session, so
# session c is made last, a second after session d.
$TMUX kill-session -t a || exit 1
$TMUX kill-session -t b || exit 1
$TMUX new -d -x80 -y24 -s d -n d0 'sleep 100' || exit 1
sleep 1
$TMUX new -d -x80 -y24 -s c -n c0 'sleep 100' || exit 1
$TMUX neww -d -t c:1 -n c1 'sleep 100' || exit 1
$TMUX neww -d -t c:2 -n c2 'sleep 100' || exit 1
$TMUX neww -d -t c:3 -n c3 'sleep 100' || exit 1
$TMUX set -g renumber-windows on || exit 1
$TMUX select-window -t c:1 || exit 1
check '' c '0:c0* 1:c2 2:c3 ' move-window -d -t d:5
chk d '0:d0* 5:c1 '
check '' c '0:c0* 2:c3 ' move-window -d -s c:1 -t d:6
chk d '0:d0* 5:c1 6:c2 '

$TMUX kill-server 2>/dev/null
exit 0
