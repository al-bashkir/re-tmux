#!/bin/sh

# The destroy-unattached option for a detached session: on destroys it, off
# keeps it, keep-last destroys it unless it is the last session of its group
# (a session with no group is kept), and keep-group destroys it unless it is
# the last session of its group (a session with no group goes). The server
# runs the check when a client is lost, so a session goes when the command
# that sets the option ends. Sessions with and without groups, and a group
# with an attached member.

PATH=/bin:/usr/bin
TERM=screen
. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestDUKEEP$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp -d)
IN=$TMP/in
PID=
cleanup()
{
	exec 3>&- 2>/dev/null
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	$TMUX kill-server 2>/dev/null
	rm -rf "$TMP"
}
trap cleanup 0 1 15

fail() { echo "$1" >&2; exit 1; }

sessions() { $TMUX list-sessions -F '#{session_name}' | sort | tr '\n' ' '; }

# set_opt SESSION VALUE: set the option; two more commands make sure that the
# server has handled the loss of the client of the set command.
set_opt()
{
	$TMUX set -t "$1" destroy-unattached "$2" || fail "set $1 $2"
	$TMUX has-session -t keep || fail "has-session keep"
	$TMUX has-session -t keep || fail "has-session keep"
}

# expect NAME LIST
expect()
{
	got=$(sessions)
	[ "$got" = "$2" ] || fail "$1: '$got', expected '$2'"
}

new_session() { $TMUX new -d -s "$1" 'sleep 1000' || fail "new -s $1"; }
new_grouped() { $TMUX new -d -s "$1" -t "$2" || fail "new -s $1 -t $2"; }

# next_case: stop the server of the last case, and use a new socket for the
# next one (a new server on the socket of a server that has just exited can
# fail with "server exited unexpectedly").
next_case()
{
	stop_server $TMUX
	N=$((N + 1))
	TMUX="$TEST_TMUX -LtestDUKEEP$$n$N -f/dev/null"
}
N=0

# No group: on and keep-group destroy, off and keep-last keep.
new_session keep
new_session on1
new_session off1
new_session last1
new_session group1
set_opt off1 off
expect "start" "group1 keep last1 off1 on1 "
set_opt last1 keep-last
expect "keep-last, no group" "group1 keep last1 off1 on1 "
set_opt on1 on
expect "on, no group" "group1 keep last1 off1 "
set_opt group1 keep-group
expect "keep-group, no group" "keep last1 off1 "
next_case

# A group of three with keep-last: all but the last one go.
new_session keep
new_session g1
new_grouped g2 g1
new_grouped g3 g1
set_opt g1 keep-last
expect "keep-last, first of three" "g2 g3 keep "
set_opt g2 keep-last
expect "keep-last, first of two" "g3 keep "
set_opt g3 keep-last
expect "keep-last, last of group" "g3 keep "
next_case

# The same with keep-group.
new_session keep
new_session h1
new_grouped h2 h1
new_grouped h3 h1
set_opt h1 keep-group
expect "keep-group, first of three" "h2 h3 keep "
set_opt h2 keep-group
expect "keep-group, first of two" "h3 keep "
set_opt h3 keep-group
expect "keep-group, last of group" "h3 keep "
set_opt h3 on
expect "on, last of group" "keep "
next_case

# A group with one session with off and one with on.
new_session keep
new_session p1
new_grouped p2 p1
set_opt p1 off
set_opt p2 on
expect "on and off in a group" "keep p1 "
next_case

# A group with an attached member: the detached member is not the last of
# the group.
new_session keep
new_grouped keep2 keep
new_grouped keep3 keep
mkfifo "$IN" || exit 1
$TMUX -C attach -t keep <"$IN" >/dev/null 2>&1 &
PID=$!
exec 3>"$IN"
i=0
until [ "$($TMUX list-clients -F '#{client_session}' 2>/dev/null)" = keep ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || fail "control client did not attach"
	sleep 0.1
done
set_opt keep2 keep-last
expect "keep-last, attached member" "keep keep3 "
set_opt keep3 keep-group
expect "keep-group, attached member" "keep "
set_opt keep on
expect "on, attached session" "keep "
exec 3>&-
wait "$PID"
PID=
next_case

exit 0
