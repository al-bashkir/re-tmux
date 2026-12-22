#!/bin/sh
# Fails on tmux 3.8 on purpose: a change of the background colour of the terminal draws the client again.

# The outer pane sends an OSC 11 reply with a new background colour to the
# inner client. The inner server must draw the client again.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

. ./regress-common.inc

OUT=$(mktemp)
trap 'rm -f "$OUT"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null' 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX2 new -d -x40 -y10 'echo MARKER; sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
wait_for_text MARKER $TMUX capturep -p || fail "the client did not draw"
# Let the requests of the start time out, so no other reply draws the client.
sleep 4

$TMUX pipe-pane -O "cat >$OUT" || exit 1
$TMUX send -l "$(printf '\033]11;rgb:1111/2222/3333\033\\')" || exit 1
wait_until grep -q MARKER "$OUT" || fail "no redraw after OSC 11"
exit 0
