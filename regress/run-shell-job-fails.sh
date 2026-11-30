#!/bin/sh

# When the server cannot run the job (fork fails because the process limit is
# reached), run-shell reports "failed to run command" and returns instead of
# waiting for ever.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v prlimit >/dev/null 2>&1 || { echo "no prlimit, skipped"; exit 0; }

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x20 -y5 cat || exit 1
pid=$($TMUX display -p '#{pid}')
# A user without the privilege to pass the limit cannot fork any more.
prlimit --pid "$pid" --nproc=1: || { echo "prlimit failed, skipped"; $TMUX kill-server; exit 0; }

out=$(timeout 10 $TMUX run-shell 'true' 2>&1)
rc=$?
[ $rc -eq 124 ] && fail "run-shell hangs"
case "$out" in
*'failed to run command: true'*) ;;
*) fail "message: $out (rc=$rc)" ;;
esac

# The server is still there.
[ "$($TMUX display -p ok)" = ok ] || fail "server"

$TMUX kill-server 2>/dev/null
exit 0
