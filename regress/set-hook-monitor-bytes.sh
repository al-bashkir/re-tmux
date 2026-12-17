#!/bin/sh

# set-hook -B keeps the bytes of the format of the subscription, also those that
# are not valid UTF-8 (\200 and \351): the monitor uses them, show-hooks -B
# lists them, and the error of a bad subscription shows them.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
. ./regress-common.inc

fail()
{
	echo "$*" >&2
	stop_server $TMUX
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup EXIT

val() { $TMUX show-options -gqv "$1" 2>&1; }

# wait_for OPTION VALUE: the monitors are checked once a second.
wait_for()
{
	i=0
	while [ $i -lt 60 ]; do
		[ "$(val "$1")" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.2
	done
	fail "$1: got '$(val "$1")', want '$2'"
}

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"

n=0
for byte in '\200' '\351'; do
	n=$((n + 1))
	bad=$(printf "x${byte}y")

	# The error of a subscription that has no format shows the bytes.
	got=$($TMUX set-hook -g -B "@bad$bad" 2>&1) && fail "$byte: no error"
	[ "$got" = "invalid subscription: @bad$bad" ] ||
		fail "$byte: got '$got', want 'invalid subscription: @bad$bad'"

	# The format has the bytes: it is true only for this value of the option.
	$TMUX set -g "@v$n" start || fail "$byte: set @v$n failed"
	$TMUX set-hook -g -T -B "@m$n::#{==:#{@v$n},$bad}" "set -g @r$n yes" ||
		fail "$byte: set-hook -B failed"
	[ "$($TMUX show-hooks -g -B "@m$n")" = "@m$n::#{==:#{@v$n},$bad}" ] ||
		fail "$byte: show-hooks -B: '$($TMUX show-hooks -g -B "@m$n")'"
	sleep 1.5
	$TMUX set -g "@v$n" "$bad" || fail "$byte: set @v$n failed"
	wait_for "@r$n" yes
done

exit 0
