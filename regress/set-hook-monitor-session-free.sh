#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 keeps a destroyed session that has a monitor.

# A hook with a monitor on a session does not keep the session after it is
# destroyed: the server log says that the session is freed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
case $TEST_TMUX in
/*) ;;
*) TEST_TMUX=$PWD/$TEST_TMUX ;;
esac
TMUX="$TEST_TMUX -f/dev/null -Ltest"

. ./regress-common.inc

DIR=$(test_tmpdir) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -rf "$DIR"' EXIT
$TMUX kill-server 2>/dev/null

# The log files of -vv are written to the directory of the server.
(cd "$DIR" && $TMUX -vv new-session -d -s keep cat) || exit 1
$TMUX new-session -d -s gone cat || exit 1
$TMUX set-hook -t gone -B '@m::#{@v}' 'set -g @x 1' || exit 1
$TMUX kill-session -t gone || exit 1

freed() { grep -q 'session gone freed' "$DIR"/*server*.log; }
wait_until freed || { echo "the destroyed session is not freed" >&2; exit 1; }
exit 0
