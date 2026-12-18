#!/bin/sh

# Fails on tmux 3.8 on purpose (3.8 hangs): the title of a popup is drawn in the width of the popup less 4. C computes this in unsigned arithmetic, so for a popup of 3 columns the width wraps to 4294967295. A title with a fill style (#[fill=...]) then clears that many cells, and the server of 3.8 spins at 100% CPU and does not answer. In retmux the width of the title is clamped to 0 for a popup of less than 4 columns: the title is never drawn past the box, and the server answers.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"
spid=
opid=

# A server that hangs does not answer kill-server, so it is killed by its pid.
cleanup()
{
	[ -z "$spid" ] || kill -9 "$spid" 2>/dev/null
	[ -z "$opid" ] || kill -9 "$opid" 2>/dev/null
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
# There is no EXIT trap: the shell runs it again in the subshell of a command
# substitution, and that would kill the servers.
trap 'cleanup; exit 1' 1 15

fail()
{
	echo "$*" >&2
	cleanup
	exit 1
}

# The client is 20 by 8 in a window of the outer server, with no status line.
$TMUX new-session -d -s s -x 20 -y 8 sleep 100 || fail "new-session failed"
$TMUX set -g status off || fail "set failed"
spid=$($TMUX display-message -p '#{pid}')
$TMUX2 new-session -d -x 20 -y 8 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
opid=$($TMUX2 display-message -p '#{pid}')
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# pop WANT ARGS...: display-popup with the arguments, at the top left, puts the
# lines WANT (the lines are separated by "|") at the top of the outer screen.
# The server must answer within 3 seconds after it.
pop()
{
	want=$1
	shift
	$TMUX display-popup -c "$C" -x 0 "$@" -E 'sleep 100' >/dev/null 2>&1 &
	pid=$!
	n=0
	while :; do
		got=$(timeout -s KILL 3 $TMUX2 capture-pane -p | sed 's/ *$//' | head -n "$(printf '%s\n' "$want" | tr '|' '\n' | wc -l | tr -d ' ')" | tr '\n' '|')
		got=${got%|}
		[ "$got" = "$want" ] && break
		n=$((n + 1))
		[ $n -le 30 ] || break
		sleep 0.1
	done
	# The answer goes to a file: the server of the client holds a copy of its
	# output, so a command substitution would wait for a server that hangs.
	rm -f "$OUT/alive"
	timeout -s KILL 3 $TMUX display-message -p ok >"$OUT/alive" 2>/dev/null
	alive=$(cat "$OUT/alive")
	[ "$alive" = ok ] || fail "display-popup $*: the server does not answer"
	$TMUX display-popup -c "$C" -C >/dev/null 2>&1
	wait "$pid" 2>/dev/null
	[ "$got" = "$want" ] || fail "display-popup $*: got '$got', want '$want'"
	n=0
	until [ "$(timeout -s KILL 3 $TMUX2 capture-pane -p | sed 's/ *$//' | head -n 1)" = "" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "display-popup $*: the popup is not closed"
		sleep 0.1
	done
}

pop '┌─┐|│ │|│ │|└─┘' -y 3 -w 3 -h 4 -T '#[fill=red]abc'
pop '╔═╗|║ ║|║ ║|╚═╝' -y 3 -w 3 -h 4 -T '#[fill=red]abc' -b double
pop '┌─┐|│ │|│ │|└─┘' -y 3 -w 3 -h 4 -T 'abcdefgh'
pop '┌──┐|│  │|└──┘' -y 2 -w 4 -h 3 -T '#[fill=red]abc'
pop '┌─a─┐|│   │|└───┘' -y 2 -w 5 -h 3 -T '#[fill=red]abc'

cleanup
exit 0
