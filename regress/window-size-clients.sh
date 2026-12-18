#!/bin/sh

# The size of a window from the sizes of its clients. Control clients have the
# sizes of refresh-client -C: the window follows the smallest, the largest or
# the latest client (window-size), a size of a client for one window clamps it
# (refresh-client -C @window:WxH), a client with ignore-size does not count
# while another client does, and a control client with no size does not count.
# With aggressive-resize only the clients that show the window as their current
# window count. A manual window keeps its size (resize-window), and
# resize-window -A and -a size it from the largest and the smallest client. A
# new window gets its size from the clients of the session, and from the
# default-size option if no client has a size.

PATH=/bin:/usr/bin
TERM=screen
. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)

DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR=$DIR
export TMUX_TMPDIR
TMUX="$TEST_TMUX -LtestWSC$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestWSCo$$ -f/dev/null"
$TMUX kill-server 2>/dev/null
$OUTER kill-server 2>/dev/null

PIDS=
cleanup()
{
	exec 3>&- 4>&- 5>&- 2>/dev/null
	for p in $PIDS; do kill "$p" 2>/dev/null; done
	stop_server $OUTER
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail() { echo "$*" >&2; exit 1; }

# attach FD NAME SESSION: a control client that reads its commands from the
# fifo NAME (the shell keeps it open on FD) and writes to NAME.out.
attach()
{
	mkfifo "$DIR/$2.in" || fail "mkfifo $2"
	: >"$DIR/$2.out"
	$TMUX -C attach -t "$3" <"$DIR/$2.in" >"$DIR/$2.out" 2>&1 &
	PIDS="$PIDS $!"
	eval "exec $1>\"$DIR/$2.in\""
	n=0
	send "$1" "display-message -p READY-$2"
	wait_out "$2" "READY-$2"
}

# send FD COMMAND: a command for a control client.
send() { eval "printf '%s\\n' \"\$2\" >&$1"; }

# wait_out NAME TEXT: wait until the control client has printed the text.
wait_out()
{
	i=0
	while [ $i -lt 100 ]; do
		grep -F -- "$2" "$DIR/$1.out" >/dev/null 2>&1 && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "no '$2' from $1"
}

# run FD NAME COMMAND: a command for a control client, and wait until it has run.
STEP=0
run()
{
	STEP=$((STEP + 1))
	send "$1" "$3"
	send "$1" "display-message -p STEP-$STEP"
	wait_out "$2" "STEP-$STEP"
}

# size NAME TARGET WIDTHxHEIGHT: the size of a window, as the clients and the
# options make it. A resize that has to wait for the loop is polled.
size()
{
	i=0
	while [ $i -lt 50 ]; do
		got=$($TMUX display-message -p -t "$2" '#{window_width}x#{window_height}')
		[ "$got" = "$3" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$1: $2 is $got, expected $3"
}

$TMUX new-session -d -s main -x 80 -y 24 || fail "new main"
$TMUX new-window -d -t main: || fail "new window"
$TMUX new-session -d -s other -x 80 -y 24 || fail "new other"
$TMUX set -g window-size smallest || fail "set window-size"
W0=$($TMUX display-message -p -t main:0 '#{window_id}')

# Two sized clients on one window: A is 100x30 and B is 70x40, so the smallest
# is 70x30 and the largest 100x40. B attached last, so it is the latest client.
attach 3 a main
attach 4 b main
run 3 a 'refresh-client -C 100x30'
run 4 b 'refresh-client -C 70x40'
size "smallest" main:0 70x30
size "smallest, other window" main:1 70x30
$TMUX set -g window-size largest
size "largest" main:0 100x40
$TMUX set -g window-size latest
size "latest, B attached last" main:0 70x40
run 3 a 'select-window -t main:0'
size "latest, A selects" main:0 100x30
run 4 b 'select-window -t main:0'
size "latest, B selects" main:0 70x40
run 4 b 'refresh-client -C 60x35'
size "latest, B resized" main:0 60x35
run 4 b 'refresh-client -C 70x40'
size "latest, B resized back" main:0 70x40

# A size that a client has for one window: the window can be no larger than it.
$TMUX set -g window-size smallest
run 3 a "refresh-client -C $W0:90x25"
size "window size of A, smallest" main:0 70x25
size "window size of A, other window" main:1 70x30
$TMUX set -g window-size largest
size "window size of A, largest" main:0 90x25
$TMUX set -g window-size latest
size "window size of A, latest B" main:0 70x25
run 3 a "refresh-client -C $W0:"
size "window size of A removed, latest B" main:0 70x40
$TMUX set -g window-size smallest
size "window size of A removed, smallest" main:0 70x30

# A client with ignore-size does not count while another client does.
run 3 a 'refresh-client -f ignore-size'
size "ignore-size on A" main:0 70x40
run 4 b 'refresh-client -f ignore-size'
size "ignore-size on A and B" main:0 70x30
run 4 b 'refresh-client -f !ignore-size'
size "ignore-size on B removed" main:0 70x40
run 3 a 'refresh-client -f !ignore-size'
size "ignore-size removed" main:0 70x30

# A control client with no size does not count; with a size it does.
attach 5 c main
size "C has no size" main:0 70x30
run 5 c 'refresh-client -C 40x10'
size "C has a size" main:0 40x10
run 5 c 'refresh-client -C 120x50'
size "C is larger" main:0 70x30

# A new window gets the size of the clients of its session.
$TMUX set -g window-size smallest
$TMUX new-window -d -t main:2 || fail "new-window smallest"
size "new window, smallest, by a command client" main:2 70x30
run 3 a 'new-window -d -t main:3'
size "new window, smallest, by A" main:3 70x30
$TMUX set -g window-size largest
run 3 a 'new-window -d -t main:4'
size "new window, largest, by A" main:4 120x50
run 5 c 'refresh-client -C 40x10'
run 3 a 'new-window -d -t main:5'
size "new window, largest, by A, C is small" main:5 100x40
$TMUX set -g window-size latest
run 3 a 'new-window -d -t main:6'
size "new window, latest, by A" main:6 100x30
$TMUX set -g window-size manual
$TMUX set -t main default-size 90x30
run 3 a 'new-window -d -t main:7'
size "new window, manual, default-size" main:7 90x30
$TMUX set -t main default-size 5ax6
run 3 a 'new-window -d -t main:8'
size "new window, manual, default-size that does not scan" main:8 80x24
$TMUX set -t main default-size 0x0
run 3 a 'new-window -d -t main:9'
size "new window, manual, default-size zero" main:9 1x1
$TMUX set -t main default-size 80x24
$TMUX set -g window-size smallest

# A manual window keeps its size, whatever the clients do, and resize-window
# -A and -a size it from the largest and the smallest client of its session.
$TMUX resize-window -t main:0 -x 50 -y 20 || fail "resize-window"
size "manual" main:0 50x20
run 4 b 'refresh-client -C 65x35'
size "manual, B resized" main:0 50x20
$TMUX resize-window -t main:0 -R 5 || fail "resize-window -R"
size "manual, -R" main:0 55x20
$TMUX resize-window -t main:0 -D 3 || fail "resize-window -D"
size "manual, -D" main:0 55x23
$TMUX resize-window -t main:0 -L 100 || fail "resize-window -L"
size "manual, -L too far" main:0 55x23
$TMUX resize-window -t main:0 -A || fail "resize-window -A"
size "manual, -A" main:0 100x35
run 5 c 'refresh-client -C 20x10'
$TMUX resize-window -t main:0 -a || fail "resize-window -a"
size "manual, -a" main:0 20x10
$TMUX resize-window -t main:0 -x 150 -A || fail "resize-window -x -A"
size "manual, -x then -A" main:0 100x35
$TMUX set -u -w -t main:0 window-size
size "manual removed" main:0 20x10

# The window of another session: B moves to the session other, and the window
# that is linked in both sessions counts the clients of both.
run 5 c 'refresh-client -C 120x50'
size "C back" main:0 65x30
$TMUX link-window -s main:0 -t other:5 || fail "link-window"
run 4 b 'switch-client -t other:5'
size "linked window, B shows it" main:0 65x30
run 4 b 'switch-client -t other:0'
size "linked window, B shows another" main:0 65x30
$TMUX set -g aggressive-resize on
size "aggressive-resize, A and C show it" main:0 100x30
run 4 b 'switch-client -t other:5'
size "aggressive-resize, B shows it" main:0 65x30
run 4 b 'switch-client -t other:0'
size "aggressive-resize, B shows another" main:0 100x30
size "aggressive-resize, the window of B" other:0 65x35
$TMUX set -g window-size largest
size "aggressive-resize, largest" main:0 120x50
run 4 b 'refresh-client -C 130x60'
size "aggressive-resize, largest, B is large" main:0 120x50
size "aggressive-resize, largest, the window of B" other:0 130x60
$TMUX set -g aggressive-resize off
size "aggressive-resize off, largest, B is large" main:0 130x60
$TMUX set -g window-size smallest
run 4 b 'refresh-client -C 65x35'

# A client with a terminal: the status line takes lines from the size. A
# second server runs the client in a window of 60 by 20.
$TMUX new-session -d -s third -x 80 -y 24 || fail "new third"
$OUTER new-session -d -x 60 -y 20 "$TMUX attach -t third" || fail "attach third"
size "client with a terminal" third:0 60x19
$TMUX set -t third status off
size "client with a terminal, status off" third:0 60x20
$TMUX set -t third status 2
size "client with a terminal, two status lines" third:0 60x18
$TMUX set -t third status on
$OUTER resize-window -x 50 -y 15 || fail "resize-window of the outer server"
size "client with a terminal, resized" third:0 50x14
$TMUX set -g window-size largest
size "client with a terminal, largest" third:0 50x14
$TMUX set -g window-size latest
size "client with a terminal, latest" third:0 50x14
stop_server $OUTER

exit 0
