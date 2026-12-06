#!/bin/sh

# Sessions in a group share their windows: a change of the windows of one
# session (new-window, kill-window) is copied to the others, with the alert
# flags and the stack of last windows, and the current window of a session
# that lost it moves on. Each session keeps its own current window.
# move-window -r and renumber-windows number the windows again for one session
# only, and keep its current window, the last-window stack and the marked pane.
# #{session_group_*} count the sessions and the attached clients of the group.
# The expected strings are the ones of tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d)
IN=$TMP/in
PID=
mk() { TMUX="$TEST_TMUX -LtestSGS$1$$ -f/dev/null"; }
cleanup()
{
	exec 3>&- 4>&- 2>/dev/null
	[ -n "$PID" ] && kill $PID 2>/dev/null
	for n in 1 2 3; do mk $n; $TMUX kill-server 2>/dev/null; done
	rm -rf "$TMP"
}
trap cleanup 0 1 15

fail() { echo "$1" >&2; exit 1; }

# st SESSION: the windows (index, flags, name) and the current window.
st()
{
	l=$($TMUX list-windows -t "$1" -F '#{window_index}#{window_flags}:#{window_name}' | tr '\n' ' ')
	echo "${l}cur=$($TMUX display-message -p -t "$1:" '#{window_index}')"
}

# want A B: wait until session a has the state A and session b the state B.
want()
{
	i=0
	while [ $i -lt 100 ]; do
		sa=$(st a); sb=$(st b)
		[ "$sa" = "$1" ] && [ "$sb" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	fail "expected a '$1' b '$2' but got a '$sa' b '$sb'"
}

# group FORMAT EXPECTED: wait for a format of the group of session a.
group()
{
	i=0
	while [ $i -lt 100 ]; do
		v=$($TMUX display-message -p -t a: "$1")
		[ "$v" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	fail "expected $1 '$2' but got '$v'"
}

run() { "$@" || fail "$* failed"; }

# Windows made, selected, killed and numbered again in a group of two.
mk 1
$TMUX kill-server 2>/dev/null
run $TMUX new -d -x80 -y24 -s a -n a0 cat
run $TMUX new -d -s b -t a
for i in 1 2 3 4; do run $TMUX neww -d -t a: -n a$i cat; done
want '0*:a0 1:a1 2:a2 3:a3 4:a4 cur=0' '0*:a0 1:a1 2:a2 3:a3 4:a4 cur=0'
group '#{session_group_size} #{session_group_list} #{session_grouped}' '2 a,b 1'

# Each session has its own current window and last-window stack.
run $TMUX select-window -t a:3
want '0-:a0 1:a1 2:a2 3*:a3 4:a4 cur=3' '0*:a0 1:a1 2:a2 3:a3 4:a4 cur=0'
run $TMUX select-window -t b:2
want '0-:a0 1:a1 2:a2 3*:a3 4:a4 cur=3' '0-:a0 1:a1 2*:a2 3:a3 4:a4 cur=2'
run $TMUX select-window -t a:1
want '0:a0 1*:a1 2:a2 3-:a3 4:a4 cur=1' '0-:a0 1:a1 2*:a2 3:a3 4:a4 cur=2'
run $TMUX last-window -t a
want '0:a0 1-:a1 2:a2 3*:a3 4:a4 cur=3' '0-:a0 1:a1 2*:a2 3:a3 4:a4 cur=2'

# A window killed in a leaves b; b keeps its current window while it exists
# and its stack of last windows, and moves to another window when it is gone.
run $TMUX kill-window -t a:1
want '0-:a0 2:a2 3*:a3 4:a4 cur=3' '0-:a0 2*:a2 3:a3 4:a4 cur=2'
run $TMUX kill-window -t a:2
want '0-:a0 3*:a3 4:a4 cur=3' '0*:a0 3:a3 4:a4 cur=0'
run $TMUX select-window -t b:4
want '0-:a0 3*:a3 4:a4 cur=3' '0-:a0 3:a3 4*:a4 cur=4'
run $TMUX kill-window -t b:4
want '0-:a0 3*:a3 cur=3' '0*:a0 3:a3 cur=0'

# move-window -r numbers the windows of one session again; the other session
# of the group keeps its numbers until the next change of the group.
run $TMUX set -g renumber-windows off
run $TMUX move-window -r -t a
want '0-:a0 1*:a3 cur=1' '0*:a0 3:a3 cur=0'
run $TMUX select-window -t b:0
run $TMUX select-window -t a:0
want '0*:a0 1-:a3 cur=0' '0*:a0 3:a3 cur=0'
run $TMUX select-window -t b:3
want '0*:a0 1-:a3 cur=0' '0-:a0 3*:a3 cur=3'

# kill-window in a: both sessions get the windows of a again.
run $TMUX kill-window -t a:0
want '1*:a3 cur=1' '1*:a3 cur=1'
run $TMUX move-window -r -t b
want '1*:a3 cur=1' '0*:a3 cur=0'

# base-index is the first number of move-window -r and of renumber-windows.
run $TMUX set -g base-index 1
run $TMUX move-window -r -t a
want '1*:a3 cur=1' '0*:a3 cur=0'
run $TMUX move-window -r -t b
want '1*:a3 cur=1' '1*:a3 cur=1'
run $TMUX set -g renumber-windows on
run $TMUX neww -d -t a: -n a9
want '1*:a3 2:a9 cur=1' '1*:a3 2:a9 cur=1'
run $TMUX kill-window -t a:2
want '1*:a3 cur=1' '1*:a3 cur=1'

# The alert flags of a window are kept in the other session when the windows
# of the group are made again, and selecting the window in one session clears
# them in both. Control clients count as attached clients of the group.
mk 2
$TMUX kill-server 2>/dev/null
run $TMUX new -d -x80 -y24 -s a -n a0 cat
run $TMUX new -d -s b -t a
for i in 1 2 3 4; do run $TMUX neww -d -t a: -n a$i cat; done
group '#{session_group_size} #{session_group_attached} #{session_group_many_attached} #{session_group_attached_list}' '2 0 0 '
run $TMUX send-keys -t a:2 -H 07 0a
want '0*:a0 1:a1 2!:a2 3:a3 4:a4 cur=0' '0*:a0 1:a1 2!:a2 3:a3 4:a4 cur=0'
run $TMUX select-window -t a:3
want '0-:a0 1:a1 2!:a2 3*:a3 4:a4 cur=3' '0*:a0 1:a1 2!:a2 3:a3 4:a4 cur=0'
run $TMUX neww -d -t a: -n a5
want '0-:a0 1:a1 2!:a2 3*:a3 4:a4 5:a5 cur=3' '0*:a0 1:a1 2!:a2 3:a3 4:a4 5:a5 cur=0'
run $TMUX select-window -t b:2
want '0-:a0 1:a1 2:a2 3*:a3 4:a4 5:a5 cur=3' '0-:a0 1:a1 2*:a2 3:a3 4:a4 5:a5 cur=2'
run $TMUX kill-window -t a:1
want '0-:a0 2:a2 3*:a3 4:a4 5:a5 cur=3' '0-:a0 2*:a2 3:a3 4:a4 5:a5 cur=2'

mkfifo "$IN" "$IN.2" || exit 1
$TMUX -C attach -t a <"$IN" >/dev/null 2>&1 &
PID=$!
exec 3>"$IN"
group '#{session_group_attached} #{session_group_many_attached}' '1 0'
$TMUX -C attach -t b <"$IN.2" >/dev/null 2>&1 &
PID="$PID $!"
exec 4>"$IN.2"
group '#{session_group_attached} #{session_group_many_attached}' '2 1'
v=$($TMUX display-message -p -t b: '#{session_group_attached} #{session_attached}')
[ "$v" = '2 1' ] || fail "session b: expected '2 1' but got '$v'"

# The marked pane follows its window when the windows are numbered again.
mk 3
$TMUX kill-server 2>/dev/null
run $TMUX new -d -x80 -y24 -s a -n a0 cat
run $TMUX new -d -s b -t a
run $TMUX neww -d -t a:3 -n a3 cat
run $TMUX select-window -t a:3
run $TMUX select-window -t a:0
run $TMUX select-window -t a:3
run $TMUX select-pane -m -t a:3.0
run $TMUX move-window -r -t a
want '0-:a0 1*M:a3 cur=1' '0*:a0 3:a3 cur=0'
run $TMUX select-pane -m -t b:3.0
run $TMUX move-window -r -t b
want '0-:a0 1*:a3 cur=1' '0*:a0 1M:a3 cur=0'

exit 0
