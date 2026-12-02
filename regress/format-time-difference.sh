#!/bin/sh

# tmux 1fefb80445 "Add t/d for time difference in seconds": #{t/d:x} is the
# number of seconds between now and the time x, negative for a time in the
# future; a time of zero gives nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

# d TIME LOW HIGH: the difference for the user option @ts = TIME is LOW to HIGH.
d() {
	$TMUX set -g @ts "$1" || exit 1
	got=$($TMUX display -p '#{t/d:@ts}')
	[ -n "$got" ] && [ "$got" -ge "$2" ] && [ "$got" -le "$3" ] ||
		fail "t/d of $1: got '$got', want $2 to $3"
}

now=$(date +%s)
d $((now - 100)) 100 110
d $((now - 86400)) 86400 86410
d $((now + 1000)) -1000 -990

$TMUX set -g @ts 0 || exit 1
[ -z "$($TMUX display -p '#{t/d:@ts}')" ] || fail "t/d of zero is not empty"

# The other time modifiers still work.
$TMUX set -g @ts $((now - 100)) || exit 1
[ "$($TMUX display -p '#{t/r:@ts}')" != "" ] || fail "t/r"

$TMUX kill-server 2>/dev/null
exit 0
