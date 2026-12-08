#!/bin/sh

# The name of a hook that has a subscription (set-hook -B) keeps its bytes that
# are not valid UTF-8 (\200 and \351): show-hooks lists it with them, -B shows
# the subscription with them, the hook runs with them in #{hook}, and -u -B
# removes it. This is as in tmux 3.8.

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

dump() { printf %s "$1" | od -c | head -6; }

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
	fail "$1: got '$(dump "$(val "$1")")', want '$(dump "$2")'"
}

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"

n=0
for byte in '\200' '\351'; do
	n=$((n + 1))
	bad=$(printf "x${byte}y")
	name="@m$bad"

	$TMUX set -g "@r$n" none || fail "$byte: set failed"
	$TMUX set-hook -g -B "$name::#{session_name}" \
		'set -gF "@r'$n'" "#{hook}:#{hook_value}"' ||
		fail "$byte: set-hook -B failed"

	# The subscription and the hook have the name with its bytes.
	got=$($TMUX show-hooks -g -B "$name")
	[ "$got" = "$name::#{session_name}" ] ||
		fail "$byte: show-hooks -B: got '$(dump "$got")'"
	got=$($TMUX show-hooks -g | grep -a "^$name ")
	want="$name \"set -gF \\\"@r$n\\\" \\\"#{hook}:#{hook_value}\\\"\""
	[ "$got" = "$want" ] ||
		fail "$byte: show-hooks: got '$(dump "$got")', want '$(dump "$want")'"
	[ -z "$($TMUX show-options -g | grep -a "^$name ")" ] ||
		fail "$byte: show-options lists a hook"

	# A change of the value runs the hook, and #{hook} is the name. (The
	# monitor reads the first value at its first check: wait for it.)
	sleep 1.5
	$TMUX rename-session "two$n" || fail "$byte: rename-session failed"
	wait_for "@r$n" "$name:two$n"

	# -u -B removes the subscription.
	$TMUX set-hook -gu -B "$name" || fail "$byte: set-hook -gu -B failed"
	got=$($TMUX show-hooks -g -B "$name" 2>&1)
	[ -z "$got" ] || fail "$byte: show-hooks -B after remove: '$(dump "$got")'"
	$TMUX rename-session "three$n" || fail "$byte: rename-session failed"
	sleep 1.5
	[ "$(val "@r$n")" = "$name:two$n" ] ||
		fail "$byte: the hook ran after -u -B: '$(dump "$(val "@r$n")")'"
	$TMUX rename-session s1 || fail "$byte: rename-session failed"
done

exit 0
