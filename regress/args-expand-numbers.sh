#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 has no cause "empty" for an empty number.

# A number or a percentage in a flag of a command can be a format
# (send-keys -N, capture-pane -S and -E, new-pane -x -y -X -Y): the format is
# expanded for the target, and then the text is a number, or a percentage of
# the size of the window. The texts of the errors are the same as for the
# numbers that are not formats.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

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

# check WANT ARGS...: run the command; WANT is the exit status, a colon and
# the output (the standard error too).
check()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1)
	got="$?:$got"
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

$TMUX new-session -d -x 80 -y 24 -s t cat || fail "new-session failed"

# send-keys -N: the pane is cat, and it shows the keys.
check '1:repeat count too small' send-keys -t :.0 -N '#{e|-:0,0}' x
check '1:repeat count invalid' send-keys -t :.0 -N '#{x}' x
check '1:repeat count invalid' send-keys -t :.0 -N '' x
check '0:' send-keys -t :.0 -N '#{e|+:1,2}' x
n=0
while [ "$($TMUX capture-pane -p -t :.0 | head -1)" != xxx ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "send-keys -N: the pane shows '$($TMUX capture-pane -p -t :.0 | head -1)'"
	sleep 0.05
done

# capture-pane -S and -E.
check '0:xxx' capture-pane -p -S '#{e|-:0,1}' -E '#{e|+:0,1}' -t :.0
check '0:xxx' capture-pane -p -S 0 -E 0 -t :.0

# new-pane: the position and the size, with the pane of the window.
F='#{pane_left},#{pane_top} #{pane_width}x#{pane_height}'
check '0:11,3 40x6' new-pane -d -X '#{e|*:2,5}' -Y '10%' -P -F "$F"
check '0:6,4 18x3' new-pane -d -X 5 -Y 3 -x 20 -y 5 -P -F "$F"
check '0:41,13 18x3' new-pane -d -X '50%' -Y '50%' -x 20 -y 5 -P -F "$F"
check '0:-4,4 40x6' new-pane -d -X -5 -Y 3 -P -F "$F"
check '0:4,2 6x2' new-pane -d -x '10%' -y '20%' -P -F "$F"
check '0:14x10' new-pane -d -x '#{e|*:2,10}%' -y '50%' -P -F '#{pane_width}x#{pane_height}'
check '1:position invalid' new-pane -d -X abc -P
check '1:position empty' new-pane -d -X '' -P
check '1:position invalid' new-pane -d -Y '#{x}' -P
check '1:position invalid' new-pane -d -x 1x -P
check '1:position too large' new-pane -d -Y '200%' -P
check '1:position too large' new-pane -d -x 100000 -P
check '1:position too small' new-pane -d -x -3 -P
check '1:invalid height' new-pane -d -y 0 -P
check '1:invalid height' new-pane -d -y 1 -y 2 -x 3 -x 4 -P

exit 0
