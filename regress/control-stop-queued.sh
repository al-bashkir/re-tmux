#!/bin/sh

# A control client that is lost while output is queued for a pane: the queued
# blocks are freed in control_stop, and must not be used after they are freed
# by the pane that still lists them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

# Make glibc overwrite freed memory, so a use after free is likely to crash.
MALLOC_PERTURB_=165
GLIBC_TUNABLES=glibc.malloc.tcache_count=0
export MALLOC_PERTURB_ GLIBC_TUNABLES

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
# The control client reads nothing for 3 seconds.
(sleep 6) | timeout 30 $TMUX -C attach 2>&1 | (sleep 3; cat >/dev/null) &
sleep 1
pid=$($TMUX list-clients -F '#{client_pid}' | head -1)
[ -n "$pid" ] || fail "no control client"

# A pane which never stops, so output is queued for the client.
$TMUX respawn-pane -k 'yes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx' ||
	fail "respawn-pane"
sleep 1
kill -9 "$pid" || fail "kill"
sleep 1
$TMUX has-session 2>/dev/null || fail "the server exited"
$TMUX respawn-pane -k cat || fail "respawn-pane again"
sleep 1
$TMUX has-session 2>/dev/null || fail "the server exited later"
wait

$TMUX kill-server 2>/dev/null
exit 0
