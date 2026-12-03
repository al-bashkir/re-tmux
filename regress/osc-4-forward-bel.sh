#!/bin/sh

# The answer to a palette query that is sent on to the terminal of the client
# ends with the terminator of the query (here BEL), even when the pane has sent
# another sequence with another terminator (ST) while it waits.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

# The pane asks for the entry 200 ending with BEL, then sets its title ending with
# ST, and reads the answer (27 bytes with BEL).
$TMUX new -d -x80 -y24 \
	"stty raw -echo; sleep 2; printf '\033]4;200;?\007\033]0;x\033\\\\\\\\'; timeout --foreground 3 dd bs=1 count=27 of=$OUT 2>/dev/null" ||
	exit 1
# The outer server is the terminal of the client: it knows the colour.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
$TMUX2 set -g 'pane-colours[200]' '#102030' || exit 1
sleep 5
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

want=$(printf '\033]4;200;rgb:1010/2020/3030\007')
got=$(cat "$OUT")
[ "$got" = "$want" ] || { echo "got:"; od -c "$OUT"; exit 1; }
exit 0
