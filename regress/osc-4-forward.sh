#!/bin/sh

# A palette query (OSC 4 with ?) for an entry which the pane has not set is
# sent to the client, and the answer of the terminal is sent to the pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

# The pane waits for the client to attach, asks for entry 200 and reads the answer
# (28 bytes).
$TMUX new -d -x80 -y24 \
	"stty raw -echo; sleep 2; printf '\033]4;200;?\033\\\\'; timeout --foreground 3 dd bs=1 count=28 of=$OUT 2>/dev/null" ||
	exit 1
# The outer server is the terminal of the client: it knows the colour.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
$TMUX2 set -g 'pane-colours[200]' '#102030' || exit 1
sleep 5
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

want=$(printf '\033]4;200;rgb:1010/2020/3030\033\\')
got=$(cat "$OUT")
[ "$got" = "$want" ] || { echo "got:"; od -c "$OUT"; exit 1; }
exit 0
