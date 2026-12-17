#!/bin/sh
# A process in a pane that stops itself (SIGSTOP) gets a SIGCONT from the server, goes on and
# runs its next command, and the pane stays. A process of a pane that ends is found by its pid:
# its pane is closed (here the second window), the other pane stays.
. ./regress-common.inc
PATH=/bin:/usr/bin
TERM=screen
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
cleanup()
{
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15
fail()
{
	echo "$*" >&2
	exit 1
}
stop_server $TMUX
$TMUX new-session -d -s keep "sh -c 'kill -STOP \$\$; echo resumed >$DIR/resumed; sleep 100'" ||
	fail "new-session failed"
n=0
while [ ! -s "$DIR/resumed" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the stopped process did not go on"
	sleep 0.1
done
[ "$(cat "$DIR/resumed")" = resumed ] || fail "wrong text: $(cat "$DIR/resumed")"
[ "$($TMUX display-message -p '#{pane_dead}')" = 0 ] || fail "the pane is dead"
$TMUX new-window -d "sh -c 'echo gone >$DIR/gone'" || fail "new-window failed"
n=0
while [ "$($TMUX list-windows | wc -l)" -ne 1 ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the window of the ended process stays"
	sleep 0.1
done
[ "$(cat "$DIR/gone")" = gone ] || fail "the second process did not run"
exit 0
