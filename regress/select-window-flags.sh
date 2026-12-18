#!/bin/sh

. ./regress-common.inc

# select-window with -n, -p, -l and -T, and next-window, previous-window and
# last-window: the window that is current after each command, the errors, and
# the after-select-window hook (it fires after a command that does not fail,
# also when -T or a target that is the current window moves nothing).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
stop_server $TMUX

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
cur() { $TMUX display-message -p '#{window_index}'; }
# step WANT-INDEX WANT-ERROR COMMAND...: run a command, check the current
# window and the error text ("" for none).
step() {
	want=$1; werr=$2; shift 2
	err=$($TMUX "$@" 2>&1)
	[ "$err" = "$werr" ] || fail "$*: error '$err' (wanted '$werr')"
	[ "$(cur)" = "$want" ] || fail "$*: current $(cur) (wanted $want)"
}

$TMUX new -d -x80 -y24 -s s 'sleep 100' || exit 1
$TMUX neww -d 'sleep 100' || exit 1
$TMUX neww -d 'sleep 100' || exit 1
$TMUX set -g @n 0 || exit 1
$TMUX set-hook -g after-select-window 'set -gF @n "#{e|+:#{@n},1}"' || exit 1
hooks() { $TMUX show -gv @n; }

# No last window yet.
step 0 'no last window' last-window
step 0 'no last window' select-window -l
step 0 'no last window' select-window -l -t s:0
[ "$(hooks)" = 0 ] || fail "hook after errors: $(hooks)"

step 1 '' next-window
step 2 '' select-window -n
step 0 '' next-window
step 2 '' previous-window
step 1 '' select-window -p
# -p and -n move the current window of the session, not the target window.
step 0 '' select-window -p -t s:2
step 2 '' prev -t s
step 0 '' select-window -t s:0
[ "$(hooks)" = 8 ] || fail "hook after moves: $(hooks)"

# The last window is the one before the last move.
step 1 '' select-window -t s:1
step 0 '' last-window
step 1 '' select-window -l
step 0 '' last
step 1 '' select-window -l -t s:2

# -T on the current window goes to the last window; on another window it
# selects it.
step 0 '' select-window -T -t s:1
step 1 '' select-window -T -t s:1
step 2 '' select-window -T -t s:2
step 1 '' select-window -T -t s:2
step 2 '' select-window -T -t s:2
step 1 '' select-window -t s:1
step 1 '' select-window -t s:1
[ "$(hooks)" = 20 ] || fail "hook after last and -T: $(hooks)"

# -T with no last window.
$TMUX kill-window -a -t s:1 || exit 1
step 1 'no last window' select-window -T -t s:1
step 1 'no previous window' previous-window
step 1 'no next window' next-window

$TMUX kill-server 2>/dev/null
exit 0
