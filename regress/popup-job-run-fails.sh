#!/bin/sh

# If the job of a popup cannot be started (here fork fails because the server
# may not make more processes) the popup is freed and the server goes on.
# NOTE: this needs prlimit; the script passes without it.

PATH=/bin:/usr/bin
TERM=screen

command -v prlimit >/dev/null 2>&1 || exit 0

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
client=$($TMUX list-clients -F '#{client_name}')
pid=$($TMUX display-message -p '#{pid}')

# Nothing can fork now (the user has more than one process).
prlimit --pid "$pid" --nproc=1:1 || exit 0
$TMUX display-popup -c "$client" -E 'sleep 100'
$TMUX list-sessions >/dev/null 2>&1 || fail "the server is gone"
$TMUX list-clients | grep -q . || fail "the client is gone"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
