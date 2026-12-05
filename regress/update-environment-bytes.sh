#!/bin/sh

# A variable of update-environment that the client has with bytes that are not
# valid UTF-8 (here 0x80 and 0xff) is copied byte for byte into the session
# environment, as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# DISPLAY is in the default update-environment: the client of new-session
# updates the environment of the new session with it.
want=$(printf ':\200x\377y')
DISPLAY="$want" $TMUX new -d -s a 'sleep 100' || exit 1
got=$($TMUX show-environment -t a DISPLAY)
[ "$got" = "DISPLAY=$want" ] || fail "DISPLAY: '$(printf %s "$got" | od -c | head -2)'"

# A variable that the option has now.
$TMUX set -g -a update-environment XTEST_BYTES || fail "set"
want=$(printf 'z\200')
XTEST_BYTES="$want" $TMUX new -d -s b 'sleep 100' || fail "new b"
got=$($TMUX show-environment -t b XTEST_BYTES)
[ "$got" = "XTEST_BYTES=$want" ] || fail "XTEST_BYTES: '$(printf %s "$got" | od -c | head -2)'"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
