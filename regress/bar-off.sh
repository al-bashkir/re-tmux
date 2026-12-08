#!/bin/sh

# The status line is the one of tmux while the option @bar is not on. An attached client shows the
# same bottom row (with its colours) when @bar is unset, when it is empty, after @bar was set and
# unset again, and when @bar is set for another session only. With two status lines and @bar set,
# the second line stays the line that tmux draws.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# bottom: the last row alone (capture-pane leaves out a code that the row before it has set already).
bottom() { $TMUX2 capture-pane -ep -t0 -S 23 -E 23; }
# shot MARK: the bottom row (with its codes) once status-right is MARK. The server handles the
# commands in order, so a row with the mark is drawn after the commands that came before.
shot() {
	$TMUX set -g status-right "$1" || fail "set failed"
	wait_until "the status line has no $1" "bottom | grep -q '$1'"
	bottom
}

stop_server $TMUX2
stop_server $TMUX

$TMUX new -d -x80 -y24 -s A cat || fail "new failed"
$TMUX new -d -x80 -y24 -s B cat || fail "new failed"
$TMUX set -g status-left 'L ' || fail "set failed"
$TMUX set -g status-style bg=colour60,fg=colour253 || fail "set failed"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t A" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'

# The rows of tmux with @bar unset: two marks, so that a row is never the one of the step before.
base1=$(shot R1)
base2=$(shot R2)
[ "$base1" != "$base2" ] || fail "the rows do not change with the mark"

check() {
	[ "$(shot R1)" = "$base1" ] || fail "$1: the row is not the one of tmux"
	[ "$(shot R2)" = "$base2" ] || fail "$1: the row is not the one of tmux (mark 2)"
}

$TMUX set -g @bar "" || fail "set failed"
check "empty @bar"

$TMUX set -g @bar sessions || fail "set failed"
$TMUX set -gu @bar || fail "set failed"
check "@bar unset again"

# An option of the session B does not change the client of the session A.
$TMUX set -t B @bar sessions || fail "set failed"
check "@bar of another session"
$TMUX set -u -t B @bar || fail "set failed"

# With two lines, the second one stays the line of tmux.
line() {
	$TMUX set -g @mark "$1" || fail "set failed"
	wait_until "no LINE $1" "bottom | grep -q 'LINE $1'"
	bottom
}
$TMUX set -g status 2 || fail "set failed"
$TMUX set -g 'status-format[1]' 'LINE #{@mark}' || fail "set failed"
two3=$(line 3)
two4=$(line 4)
$TMUX set -g @bar sessions || fail "set failed"
[ "$(line 3)" = "$two3" ] || fail "the second line has changed"
$TMUX set -g @bar "" || fail "set failed"
[ "$(line 4)" = "$two4" ] || fail "the second line has changed (bar off)"

cleanup
exit 0
