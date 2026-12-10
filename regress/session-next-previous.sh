#!/bin/sh

# The next and previous session (switch-client -n and -p, and detach-on-destroy
# next and previous) are found in the sorted list of sessions, in name order
# unless switch-client has -O, and they wrap round. With one session, the next
# and the previous session is that session: switch-client does not fail.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
attach() {
	stop_server $TMUX2
	$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach -t $1" || exit 1
	sleep 1
}
session() { $TMUX lsc -F '#{client_session}'; }

$TMUX new -d -s a -x80 -y24 cat || exit 1
$TMUX new -d -s b cat || exit 1
$TMUX new -d -s c cat || exit 1
attach b

# Destroying m, which is last by name: the previous is c and the next wraps to a.
$TMUX set -g detach-on-destroy previous || exit 1
$TMUX new -d -s m cat || exit 1
$TMUX switch-client -t m || exit 1
sleep 0.3
$TMUX kill-session -t m || exit 1
sleep 0.3
[ "$(session)" = c ] || fail "previous: client in '$(session)', want c"

$TMUX set -g detach-on-destroy next || exit 1
$TMUX new -d -s m cat || exit 1
$TMUX switch-client -t m || exit 1
sleep 0.3
$TMUX kill-session -t m || exit 1
sleep 0.3
[ "$(session)" = a ] || fail "next: client in '$(session)', want a"

# One session: the client stays in it and the commands do not fail.
$TMUX kill-session -t b || exit 1
$TMUX kill-session -t c || exit 1
sleep 0.3
[ "$(session)" = a ] || fail "one session: client in '$(session)', want a"
$TMUX switch-client -n || fail "switch-client -n with one session"
$TMUX switch-client -p || fail "switch-client -p with one session"
[ "$(session)" = a ] || fail "one session: client moved to '$(session)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
