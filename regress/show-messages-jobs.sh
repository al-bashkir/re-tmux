#!/bin/sh

# show-messages -J lists the jobs that run, the newest first, as
# "Job N: command [fd=F, pid=P, status=S]" with N from 0. Jobs of run-shell
# -b and of if-shell -b are in the list while they run, a job that has ended
# is not, a run-shell with a delay has no job until the delay has passed, and
# -J takes no argument. The jobs read a fifo and end when the script opens
# it for writing and closes it again.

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# jobs_: the list of jobs, without the descriptor and the process ID.
jobs_()
{
	out=$($TMUX show-messages -J) || fail "show-messages -J failed"
	printf '%s\n' "$out" | sed 's/ \[fd=[0-9]*, pid=[0-9]*, status=/ [status=/' | paste -s -d '|' -
}

# check: every line has a descriptor and a process ID that are numbers.
check()
{
	$TMUX show-messages -J | grep -qvE '^Job [0-9]+: .* \[fd=[0-9]+, pid=[0-9]+, status=[0-9]+\]$' &&
		fail "a line of show-messages -J is not in the form: $($TMUX show-messages -J)"
}

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# No job: an empty list, and it is not an error.
want "empty" "$(jobs_)" ""

# Three jobs: the newest is Job 0.
$TMUX run-shell -b 'cat f; echo one' || fail "run-shell failed"
$TMUX run-shell -b 'cat f; echo two' || fail "run-shell failed"
$TMUX run-shell -b 'cat f' || fail "run-shell failed"
three="Job 0: cat f [status=0]|Job 1: cat f; echo two [status=0]|Job 2: cat f; echo one [status=0]"
want "three" "$(jobs_)" "$three"
check

# A command that runs in the foreground has no job in the list when it ends.
want "foreground" "$($TMUX run-shell 'echo hi')" "hi"
want "foreground list" "$(jobs_)" "$three"

# if-shell -b is a job too, and it is the newest.
$TMUX if-shell -b 'cat f; echo three' 'display-message x' || fail "if-shell failed"
four="Job 0: cat f; echo three [status=0]|Job 1: cat f [status=0]|Job 2: cat f; echo two [status=0]|Job 3: cat f; echo one [status=0]"
want "if-shell" "$(jobs_)" "$four"

# A job that ends goes from the list.
$TMUX run-shell -b 'exit 0' || fail "run-shell exit failed"
n=0
until [ "$(jobs_)" = "$four" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the job that ended is in the list: '$(jobs_)'"
	sleep 0.1
done

# A delay: no job until it has passed.
$TMUX run-shell -b -d 600 'cat f' || fail "run-shell -d failed"
want "delay" "$(jobs_)" "$four"

# All the jobs end when the fifo is released.
release
n=0
until [ "$(jobs_)" = "" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the jobs did not end: '$(jobs_)'"
	sleep 0.1
done

# Errors.
want "argument" "$(err show-messages -J extra)" "command show-messages: too many arguments (need at most 0)"
want "flag" "$(err show-messages -x)" "command show-messages: unknown flag -x"

exit 0
