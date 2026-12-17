#!/bin/sh

# new-window -a and -b make room for the new window: the windows from the
# target index up to the first free index move up by one. At the highest
# index (INT_MAX) there is no room, and the window creation fails with the
# error "index N in use" and no change of the windows.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestNWS$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

trap '$TMUX kill-server 2>/dev/null' 0 1 15

fail() { echo "$1" >&2; exit 1; }

# check SESSION EXPECTED: compare the windows (index:name) of the session.
check()
{
	got=$($TMUX list-windows -t "$1" -F '#{window_index}:#{window_name}' | tr '\n' ' ')
	[ "$got" = "$2" ] || fail "$1: expected '$2' but got '$got'"
}

# neww SESSION ARGS...: new-window that must work.
neww()
{
	s=$1; shift
	$TMUX new-window -d -t "$s" "$@" 'sleep 1000' || fail "new-window $s $* failed"
}

# newwerr TARGET ERROR ARGS...: new-window that must fail with ERROR.
newwerr()
{
	s=$1; e=$2; shift 2
	got=$($TMUX new-window -d -t "$s" "$@" 'sleep 1000' 2>&1) && fail "new-window $s $* did not fail"
	[ "$got" = "$e" ] || fail "new-window $s $*: expected error '$e' but got '$got'"
}

$TMUX new -d -s s -n w0 'sleep 1000' || exit 1
for i in 1 2 4; do neww s:$i -n w$i; done
check s '0:w0 1:w1 2:w2 4:w4 '

# -a: the windows above the target move up until the gap at 3 is used.
neww s:1 -a -n A1
check s '0:w0 1:w1 2:A1 3:w2 4:w4 '

# -b at the first window: every window moves up, the last one into the gap at 5.
neww s:0 -b -n B0
check s '0:B0 1:w0 2:w1 3:A1 4:w2 5:w4 '

# -a with a free index after the target: nothing moves.
neww s:7 -a -n gone
check s '0:B0 1:w0 2:w1 3:A1 4:w2 5:w4 7:gone '

# -b in the middle: the gap at 6 is used.
neww s:4 -b -n B4
check s '0:B0 1:w0 2:w1 3:A1 4:B4 5:w2 6:w4 7:gone '

# -a with a gap two indexes above: the new window takes the index after the target.
neww s:5 -a -n A5
check s '0:B0 1:w0 2:w1 3:A1 4:B4 5:w2 6:A5 7:w4 8:gone '

# -a at the last window.
neww s:99 -a -n last
check s '0:B0 1:w0 2:w1 3:A1 4:B4 5:w2 6:A5 7:w4 8:gone 99:last '

# No window in the target: the new window goes after or before the current one
# (index 1, the window that was current when the session started).
$TMUX new-window -d -a -t s: -n cur 'sleep 1000' || fail "new-window -a current failed"
check s '0:B0 1:w0 2:cur 3:w1 4:A1 5:B4 6:w2 7:A5 8:w4 9:gone 99:last '
$TMUX new-window -d -b -t s: -n curb 'sleep 1000' || fail "new-window -b current failed"
check s '0:B0 1:curb 2:w0 3:cur 4:w1 5:A1 6:B4 7:w2 8:A5 9:w4 10:gone 99:last '

# The highest index. The window at INT_MAX and the ones below it have no free
# index above them, so -a and -b fail and nothing changes.
M=2147483647
$TMUX new -d -s m -n w0 'sleep 1000' || exit 1
neww m:$((M - 2)) -n m2
neww m:$((M - 1)) -n m1
neww m:$M -n m0
H="0:w0 2147483645:m2 2147483646:m1 2147483647:m0 "
check m "$H"
newwerr m:$((M - 2)) 'create window failed: index 2147483645 in use' -b -n x1
newwerr m:$((M - 2)) 'create window failed: index 2147483645 in use' -a -n x2
newwerr m:$M 'create window failed: index 2147483647 in use' -a -n x3
newwerr m:$M 'create window failed: index 2147483647 in use' -b -n x4
check m "$H"
# A target far below still has room.
neww m:0 -a -n x5
check m '0:w0 1:x5 2147483645:m2 2147483646:m1 2147483647:m0 '
neww m:0 -b -n x6
check m '0:x6 1:w0 2:x5 2147483645:m2 2147483646:m1 2147483647:m0 '

# A gap at INT_MAX - 1: -b moves the target up into it. After that the run of
# windows reaches INT_MAX, so -a fails (INT_MAX itself is never a free index
# for the shuffle).
$TMUX new -d -s q -n w0 'sleep 1000' || exit 1
neww q:$((M - 2)) -n q2
neww q:$M -n q0
check q '0:w0 2147483645:q2 2147483647:q0 '
neww q:$((M - 2)) -b -n y1
check q '0:w0 2147483645:y1 2147483646:q2 2147483647:q0 '
newwerr q:$((M - 2)) 'create window failed: index 2147483645 in use' -a -n y2
check q '0:w0 2147483645:y1 2147483646:q2 2147483647:q0 '

$TMUX has-session || fail "the server is gone"
exit 0
