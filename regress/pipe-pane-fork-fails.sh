#!/bin/sh

# When pipe-pane cannot fork (the process limit is reached), it reports the
# error and does not leak the two sockets it made.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v prlimit >/dev/null 2>&1 || { echo "no prlimit, skipped"; exit 0; }

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x20 -y5 cat || exit 1
pid=$($TMUX display -p '#{pid}')
[ -d /proc/$pid/fd ] || { echo "no /proc, skipped"; $TMUX kill-server; exit 0; }
prlimit --pid "$pid" --nproc=1: || { echo "prlimit failed, skipped"; $TMUX kill-server; exit 0; }

before=$(ls /proc/$pid/fd | wc -l)
out=$($TMUX pipe-pane 'cat >/dev/null' 2>&1)
case "$out" in
*'fork error'*) ;;
*) fail "message: $out" ;;
esac
after=$(ls /proc/$pid/fd | wc -l)
[ "$before" = "$after" ] || fail "descriptors: $before before, $after after"

$TMUX kill-server 2>/dev/null
exit 0
