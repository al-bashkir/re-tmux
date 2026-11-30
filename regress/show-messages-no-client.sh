#!/bin/sh

# show-messages works when there is no client to use as the target.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 || exit 1

out=$($TMUX show-messages 2>&1) || fail "show-messages: $out"
case "$out" in
*"command: new-session -d"*) ;;
*) fail "show-messages: '$out'" ;;
esac
out=$($TMUX show-messages -T 2>&1) || fail "show-messages -T: $out"
out=$($TMUX show-messages -J 2>&1) || fail "show-messages -J: $out"
out=$($TMUX show-messages -T -t nosuchclient 2>&1) || fail "show-messages -T -t: $out"
[ "$($TMUX display -p alive)" = alive ] || fail "the server is gone"

$TMUX kill-server 2>/dev/null
exit 0
