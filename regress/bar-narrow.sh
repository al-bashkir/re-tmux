#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# set -g @bar-narrow WORDS: a client narrower than @bar-narrow-width (140 by default) draws the
# words of @bar-narrow in place of those of @bar. A wider client, or no @bar-narrow, draws @bar.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -p -t0 2>&1)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# bar: the last row of the client, the bar.
bar() { $TMUX2 capture-pane -p -t0 | tail -n 1; }
has_tabs() { bar | grep -q 'nvim'; }

stop_server $TMUX2
stop_server $TMUX

$TMUX new -d -x80 -y24 -s main -n nvim cat || fail "new failed"
$TMUX set -g @bar "sessions windows" || fail "set failed"
$TMUX2 new -d -x100 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'

wait_until "no tabs without @bar-narrow" 'has_tabs'
wait_until "no session in the bar" 'bar | grep -q main'

$TMUX set -g @bar-narrow sessions || fail "set failed"
wait_until "a client of 100 columns does not use @bar-narrow" '! has_tabs'
wait_until "no session in the narrow bar" 'bar | grep -q main'

$TMUX set -g @bar-narrow-width 80 || fail "set failed"
wait_until "a client wider than @bar-narrow-width uses @bar-narrow" 'has_tabs'

$TMUX set -g @bar-narrow-width 101 || fail "set failed"
wait_until "a client narrower than @bar-narrow-width does not use @bar-narrow" '! has_tabs'

$TMUX set -gu @bar-narrow || fail "set failed"
wait_until "no tabs after @bar-narrow is unset" 'has_tabs'

cleanup
exit 0
