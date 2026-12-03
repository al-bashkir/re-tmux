#!/bin/sh

# A redraw is deferred while the client is blocked, also when nothing is left
# in the output buffer of the client (tmux bb750b07bc): the buffer is drained
# when the client is blocked, and a redraw then would be discarded and leave
# artifacts. The debug log says "redraw deferred (blocked)". The client is
# blocked by stopping the outer server, which stops reading the terminal of
# the client, while the pane writes a lot.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

outer=
fail() {
	echo "$1"
	[ -n "$outer" ] && kill -CONT "$outer" 2>/dev/null
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$DIR"
	exit 1
}

# The server of the tested tmux writes its log in the current directory.
cd "$DIR" || exit 1
$TMUX -v new -d -x80 -y24 -s main 'sleep 100' || fail "new"
$TMUX set -g status off || fail "set"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || fail "new outer"
sleep 1
outer=$($TMUX2 display -p '#{pid}')
[ -n "$outer" ] || fail "no outer pid"

# Stop the outer server and write much to the pane, to the screen and in the history.
kill -STOP "$outer" || fail "kill -STOP"
$TMUX respawn-pane -k -t main:0.0 'seq 1 200000 | while read n; do printf "line %d abcdefghijklmnopqrstuvwxyz\\r\\n" $n; done; sleep 100' || fail "respawn-pane"
sleep 5
kill -CONT "$outer" || fail "kill -CONT"
outer=
sleep 2

log=$(ls "$DIR"/tmux-server-*.log 2>/dev/null | head -n 1)
[ -n "$log" ] || fail "no server log"
grep -q "redraw deferred" "$log" || fail "no deferred redraw at all"
grep -q "redraw deferred (blocked)" "$log" || fail "no 'redraw deferred (blocked)' in the log"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
rm -rf "$DIR"
exit 0
