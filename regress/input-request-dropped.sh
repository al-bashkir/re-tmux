#!/bin/sh

# A palette request that comes before the one that the terminal answers is
# dropped at once: a reply of tmux that the pane asks for after it does not wait
# for the request that nobody answers.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

# The pane waits for the client to attach, asks for the entries 201 (which
# nobody has set) and 200, waits for the answer, then asks for the status
# (DSR 5) and reads both answers (28 + 4 bytes).
$TMUX new -d -x80 -y24 \
	"stty raw -echo; sleep 2; printf '\033]4;201;?\033\\\\\033]4;200;?\033\\\\'; sleep 1; printf '\033[5n'; timeout --foreground 3 dd bs=1 count=32 of=$OUT 2>/dev/null" ||
	exit 1
# The outer server is the terminal of the client: it knows the colour 200.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
$TMUX2 set -g 'pane-colours[200]' '#102030' || exit 1
sleep 7
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

want=$(printf '\033]4;200;rgb:1010/2020/3030\033\\\033[0n')
got=$(cat "$OUT")
[ "$got" = "$want" ] || { echo "got:"; od -c "$OUT"; exit 1; }
exit 0
