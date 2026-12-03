#!/bin/sh

# When the server cannot run the job (fork fails because the process limit is
# reached), copy-pipe does not stop the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v prlimit >/dev/null 2>&1 || { echo "no prlimit, skipped"; exit 0; }

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x20 -y5 "printf 'hello\n'; cat" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send -X select-line || exit 1
pid=$($TMUX display -p '#{pid}')
prlimit --pid "$pid" --nproc=1: || { echo "prlimit failed, skipped"; $TMUX kill-server; exit 0; }

$TMUX send -X copy-pipe 'cat >/dev/null'
$TMUX has-session 2>/dev/null || fail "the server exited"
[ "$($TMUX display -p ok)" = ok ] || fail "server"

$TMUX kill-server 2>/dev/null
exit 0
