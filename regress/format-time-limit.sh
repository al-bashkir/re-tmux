#!/bin/sh

# A format that nests without end in width (each level expands the next one
# twice, 2^40 times in all) stops after a short time limit (100 ms) with a
# shorter result, and the server goes on. Without the limit it would not
# finish.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

# Without the time limit the server loops for ever and cannot be asked to
# exit: stop it by the pid it told us.
pid=
fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null &
	sleep 1
	[ -n "$pid" ] && kill -9 "$pid" 2>/dev/null
	exit 1
}

$TMUX new -d -x40 -y10 || exit 1
pid=$($TMUX display-message -p '#{pid}')
$TMUX set @l0 x || exit 1
i=1
while [ $i -le 40 ]; do
	$TMUX set @l$i "#{E:@l$((i - 1))}#{E:@l$((i - 1))}" || exit 1
	i=$((i + 1))
done

# A small one is expanded in full.
[ "$($TMUX display-message -p '#{E:@l3}')" = xxxxxxxx ] || fail "small: $($TMUX display-message -p '#{E:@l3}')"

start=$(date +%s)
out=$(timeout 20 $TMUX display-message -p '#{E:@l40}' | wc -c)
end=$(date +%s)
[ $((end - start)) -lt 15 ] || fail "took $((end - start)) seconds"
[ "$out" -ge 1 ] || fail "no output"
$TMUX has-session 2>/dev/null || fail "the server is gone"

$TMUX kill-server 2>/dev/null
exit 0
