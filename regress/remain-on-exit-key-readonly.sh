#!/bin/sh

. ./regress-common.inc

# With remain-on-exit key, a key typed by a read-only client does not close
# the exited pane; a key typed by a normal client does.
# Fails on tmux 3.8 on purpose: C 3.8 lets the key of a read-only client close
# the pane (reported as tmux/tmux#5958).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
panes() { $TMUX list-panes | wc -l; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g remain-on-exit key || exit 1
$TMUX split-window -d 'true' || exit 1
sleep 1
$TMUX select-pane -t :.1 || exit 1
[ "$($TMUX list-panes -F '#{pane_dead}' | paste -sd,)" = "0,1" ] || fail "no dead pane"

# A read-only client (unset TMUX: the tty of the dead pane may be reused).
$TMUX2 new -d -x40 -y10 "env -u TMUX TERM=xterm-256color $TMUX attach -r" || exit 1
sleep 1
[ "$($TMUX list-clients -F '#{client_readonly}')" = 1 ] || fail "client is not read-only"
$TMUX2 send-keys x
sleep 1
[ "$(panes)" -eq 2 ] || fail "a read-only client closed the pane"
stop_server $TMUX2

# A normal client.
$TMUX2 new -d -x40 -y10 "env -u TMUX TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX2 send-keys x
sleep 1
[ "$(panes)" -eq 1 ] || fail "a normal client did not close the pane"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
