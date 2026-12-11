#!/bin/sh

# The text that an attached client prints in square brackets when it ends: why it ended. The client
# runs in a window of another server, which keeps the pane after the client has gone, so the text
# is read from the pane. The text "[detached and SIGHUP (from session NAME)]" needs a shell between
# the outer server and the client, because the client sends HUP to its parent. So does the text
# "[server exited unexpectedly]": the server is gone, so the pane is not marked dead with the text
# on the screen of the client, which has no history.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="$TEST_TMUX -Ltest2 -f/dev/null"

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# attach NAME SESSION [SHELL]: a client of the session, in a window of the outer server. The client
# is the process of the pane, unless a third word is given: then a shell runs it and is its parent.
attach()
{
	if [ -n "$3" ]; then
		$TMUX2 new-window -d -n "$1" "env TERM=xterm-256color $TMUX attach -t $2; sleep 1000"
	else
		$TMUX2 new-window -d -n "$1" "exec env TERM=xterm-256color $TMUX attach -t $2"
	fi || fail "outer window $1 failed"
	n=0
	until $TMUX list-clients -F '#{client_name}' 2>/dev/null |
		grep -qxF "$($TMUX2 display-message -p -t "o:$1" '#{pane_tty}')"; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1: the client is not attached"
		sleep 0.1
	done
}

# says NAME TEXT: wait (at most 10 s) until the pane of the window has a line that is TEXT.
# -S -: the text can have scrolled into the history, when the pane was marked dead.
says()
{
	n=0
	until $TMUX2 capture-pane -p -S - -t "o:$1" | grep -qxF -- "$2"; do
		n=$((n + 1))
		[ $n -le 100 ] ||
			fail "$1: want the line '$2', got: $($TMUX2 capture-pane -p -S - -t "o:$1" | grep -F '[' | tr '\n' '|')"
		sleep 0.1
	done
}

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 1000 || fail "new-session s1 failed"
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 1000 || fail "new-session s2 failed"
$TMUX set -g exit-empty off || fail "set exit-empty failed"
$TMUX2 new-session -d -s o -x 80 -y 24 -n o sleep 1000 || fail "outer new-session failed"
$TMUX2 set -g remain-on-exit on || fail "outer set failed"

# A client that is detached.
attach det s1
$TMUX detach-client -s s1 || fail "detach-client failed"
says det "[detached (from session s1)]"

# A client that is detached, and whose parent gets the signal HUP.
attach hupdet s1 shell
$TMUX detach-client -P -s s1 || fail "detach-client -P failed"
says hupdet "[detached and SIGHUP (from session s1)]"

# A client that gets the signal TERM, and one that gets HUP.
attach term s1
pid=$($TMUX2 display-message -p -t o:term '#{pane_pid}')
kill -TERM "$pid" || fail "kill TERM failed"
says term "[terminated]"

attach hup s1
pid=$($TMUX2 display-message -p -t o:hup '#{pane_pid}')
kill -HUP "$pid" || fail "kill HUP failed"
says hup "[lost tty]"

# A client whose session goes, with no other session to take: the client exits.
$TMUX set -g detach-on-destroy off || fail "set detach-on-destroy failed"
$TMUX kill-session -t s2 || fail "kill-session failed"
attach exited s1
$TMUX kill-session -t s1 || fail "second kill-session failed"
says exited "[exited]"

# A client whose server is told to exit.
$TMUX new-session -d -s s1 -x 80 -y 24 sleep 1000 || fail "second new-session failed"
attach bye s1
stop_server $TMUX || fail "kill-server failed"
says bye "[server exited]"

# A client whose server goes on its own accord.
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 1000 || fail "third new-session failed"
attach gone s2 shell
pid=$($TMUX display-message -p '#{pid}')
kill -KILL "$pid" || fail "kill KILL failed"
says gone "[server exited unexpectedly]"

exit 0
