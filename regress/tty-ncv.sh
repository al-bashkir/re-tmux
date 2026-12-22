#!/bin/sh
# Fails on tmux 3.8 on purpose: the ncv capability of the terminal is used.

# The ncv capability names the attributes that do not work with colours. tmux
# leaves them out when a cell has a colour, and keeps them when it has none.
# Here ncv=2 names underline.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

. ./regress-common.inc

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX2 new -d -x40 -y10 \
	"printf '\033[4;31mCOLOUR\033[0m\n\033[4mPLAIN\033[0m\n'; sleep 100" || exit 1
$TMUX2 set -ga terminal-overrides ',*:ncv=2' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX new -d -x40 -y10 "env TERM=xterm $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
wait_for_text PLAIN $TMUX capturep -p || fail "the client did not draw"

esc=$(printf '\033')
out=$($TMUX capturep -pe | head -2)
colour=$(printf '%s\n' "$out" | grep COLOUR)
plain=$(printf '%s\n' "$out" | grep PLAIN)
case $colour in
*"${esc}[4m"*) fail "underline is drawn with a colour" ;;
esac
case $plain in
*"${esc}[4m"*) ;;
*) fail "underline without a colour is lost" ;;
esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
