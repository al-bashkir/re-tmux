#!/bin/sh

# A job ends when its process has ended and its pipe is closed, in either
# order. If the process ends first, the job stays in the list with the process
# ID -1 while a process that it started holds the pipe, and a run-shell that
# runs in the foreground waits for the pipe. If the pipe is closed first, the
# job stays in the list with its process ID. In both cases the job goes from
# the list at the end, and the output of the job before the end is shown.
# The jobs read a fifo and end when the script opens it for writing and closes
# it again.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

# The commands run in this directory (the server starts here).
cd "$OUT" || exit 1
mkfifo f || exit 1

fail()
{
	echo "$*" >&2
	exit 1
}

# release: the jobs that wait for the fifo end.
release()
{
	exec 3<>f
	exec 3>&-
}

cleanup()
{
	release
	$TMUX kill-server 2>/dev/null || true
	cd / && rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# jobs_: the list of jobs, without the descriptor.
jobs_()
{
	out=$($TMUX show-messages -J) || fail "show-messages -J failed"
	printf '%s\n' "$out" | sed 's/ \[fd=[0-9]*, pid=/ [pid=/' | sed 's/pid=[0-9][0-9]*,/pid=N,/' | paste -s -d '|' -
}

# wait_jobs WANT: wait until the list of jobs is WANT.
wait_jobs()
{
	n=0
	until [ "$(jobs_)" = "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the list of jobs is '$(jobs_)', want '$1'"
		sleep 0.1
	done
}

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# The process ends first: the process of the job is gone (-1) and a process
# that it started holds the pipe.
$TMUX run-shell -b 'cat f & exit 3' || fail "run-shell failed"
wait_jobs "Job 0: cat f & exit 3 [pid=-1, status=768]"
release
wait_jobs ""

# The pipe is closed first: the process of the job is still there.
$TMUX run-shell -b 'exec 0<&- 1>&-; read x <f' || fail "run-shell failed"
wait_jobs "Job 0: exec 0<&- 1>&-; read x <f [pid=N, status=0]"
release
wait_jobs ""

# A run-shell in the foreground waits for the pipe, and shows the output
# from before and from after the end of its process when the job ends.
$TMUX run-shell '(cat f; echo late) & echo early' >out 2>&1 &
pid=$!
wait_jobs "Job 0: (cat f; echo late) & echo early [pid=-1, status=0]"
kill -0 "$pid" 2>/dev/null || fail "run-shell did not wait for the pipe"
want "no output yet" "$(cat out)" ""
release
wait "$pid" || fail "run-shell failed"
want "output" "$(cat out)" "early
late"
wait_jobs ""

exit 0
