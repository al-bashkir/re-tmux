#!/bin/sh

# choose-tree pads the window indexes of one depth to the same width, so the
# text after them lines up.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s main cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -t:9 cat || exit 1
$TMUX neww -d -t:10 cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

$TMUX choose-tree -N || exit 1
sleep 1
got=$($TMUX2 capture-pane -p -t0)
# Windows 0 and 9 get one space of padding for the two digits of 10.
echo "$got" | grep -q '  0: ' || fail "0 is not padded: $got"
echo "$got" | grep -q '  9: ' || fail "9 is not padded: $got"
echo "$got" | grep -q '[^ ] 10: ' || fail "10 is padded: $got"

# The names of sessions are not padded.
$TMUX new -d -s longername cat || exit 1
$TMUX2 send-keys q
sleep 1
$TMUX choose-tree -t%0 -s -N || exit 1
sleep 1
got=$($TMUX2 capture-pane -p -t0)
echo "$got" | grep -q '[-+] main: ' || fail "session main is padded: $got"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
