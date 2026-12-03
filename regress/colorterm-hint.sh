#!/bin/sh

. ./regress-common.inc

# New panes get COLORTERM=truecolor. A client sends its COLORTERM to the
# server, which logs it when it creates the terminal for the client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

TMP=$(mktemp)
DIR=$(mktemp -d)
trap "rm -rf $TMP $DIR; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

# The pane environment.
$TMUX new -d -x40 -y10 "echo \$COLORTERM >$TMP; sleep 100" || exit 1
sleep 1
[ "$(cat $TMP)" = truecolor ] || fail "pane COLORTERM: '$(cat $TMP)'"
stop_server $TMUX

# The client environment, from a pane of the outer server.
cd $DIR || exit 1
$TMUX2 -vv new -d -x40 -y10 cat || exit 1
$TMUX new -d -x40 -y10 "env COLORTERM=24bit $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
$TMUX kill-server
$TMUX2 kill-server
grep -q ' COLORTERM=24bit\( \[[^]]*\]\)\?$' $DIR/tmux-server-*.log || fail "no COLORTERM in the log"

exit 0
