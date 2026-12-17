#!/bin/sh

# next-window -a and previous-window -a: go to the next or previous window
# with an alert flag, wrap round the end of the window list, and fail with
# "no next window" or "no previous window" when no other window has an alert.
# window_flags shows the alert characters in the order #, !, ~ (# is doubled
# by the escape of the format). The session is detached, so the activity flag
# of a window is raised again when the window is selected.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
LANG=C.UTF-8
export TERM LC_ALL LANG

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d)
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -LtestWAN$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

flags()
{
	$TMUX list-windows -t s -F '#{window_index}#{window_flags}' | tr '\n' ' '
}

# wait_flags EXPECTED: wait for the flags of all windows.
wait_flags()
{
	i=0
	while [ $i -lt 100 ]; do
		value=$(flags)
		[ "$value" = "$1" ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	fail "expected flags '$1' but got '$value'"
}

# step COMMAND CURRENT FLAGS ERROR: run COMMAND, then check the error text
# (empty for none), the current window and the flags.
step()
{
	err=$($TMUX $1 -a -t s 2>&1)
	[ "$err" = "$4" ] || fail "$1 -a: expected error '$4' but got '$err'"
	wait_flags "$3"
	cur=$($TMUX display -p -t s '#{window_index}')
	[ "$cur" = "$2" ] || fail "$1 -a: expected current window $2 but got $cur"
}

bell()
{
	$TMUX send-keys -t "s:$1" -H 07 0a || fail "send-keys bell failed"
}

$TMUX new -d -x80 -y24 -s s -n w0 cat || fail "new-session failed"
for i in 1 2 3 4; do
	$TMUX neww -d -t s: -n w$i cat || fail "new-window $i failed"
done
wait_flags '0* 1 2 3 4 '

# No window has an alert.
step next-window 0 '0* 1 2 3 4 ' 'no next window'
step previous-window 0 '0* 1 2 3 4 ' 'no previous window'

# Windows 1 and 3 get a bell and the silence flag, window 1 also an activity
# flag. The silence monitor is switched off again so that its timer does not
# raise the flag a second time.
$TMUX set -w -t s:1 monitor-activity on || fail "set monitor-activity failed"
$TMUX set -w -t s:1 monitor-silence 1 || fail "set monitor-silence 1 failed"
$TMUX set -w -t s:3 monitor-silence 1 || fail "set monitor-silence 3 failed"
bell 1
bell 3
wait_flags '0* 1##!~ 2 3!~ 4 '
$TMUX set -w -t s:1 monitor-silence 0 || fail "unset monitor-silence 1 failed"
$TMUX set -w -t s:3 monitor-silence 0 || fail "unset monitor-silence 3 failed"
sleep 1
wait_flags '0* 1##!~ 2 3!~ 4 '

# Forward: the next alert, the next one after it, then round to the first.
step next-window 1 '0- 1##* 2 3!~ 4 ' ''
step next-window 3 '0 1##- 2 3* 4 ' ''
step next-window 1 '0 1##* 2 3- 4 ' ''

# The only alert is in the current window.
step previous-window 1 '0 1##* 2 3- 4 ' 'no previous window'

# Backward: from the first window round to the last alert, then down.
$TMUX select-window -t s:0 || fail "select-window 0 failed"
bell 3
wait_flags '0* 1##- 2 3! 4 '
step previous-window 3 '0- 1## 2 3* 4 ' ''
step previous-window 1 '0 1##* 2 3- 4 ' ''
step previous-window 1 '0 1##* 2 3- 4 ' 'no previous window'

exit 0
