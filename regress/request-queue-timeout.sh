#!/bin/sh

# A reply to a pane that waits behind a request to the terminal that is never
# answered is sent when the request is too old (500 milliseconds), not never
# and not at once.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
TIMES=$(mktemp)
trap "rm -f $OUT $TIMES" 0 1 15

# The pane asks for the entry 201, which nobody has set (so no answer), then for
# the status, and notes the time of the start and of the answer.
$TMUX new -d -x80 -y24 \
	"stty raw -echo; sleep 2; date +%s%3N >$TIMES; printf '\033]4;201;?\033\\\\\033[5n'; dd bs=1 count=4 of=$OUT 2>/dev/null; date +%s%3N >>$TIMES" ||
	exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 5
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

want=$(printf '\033[0n')
got=$(cat "$OUT")
[ "$got" = "$want" ] || { echo "got:"; od -c "$OUT"; exit 1; }
start=$(sed -n 1p "$TIMES")
end=$(sed -n 2p "$TIMES")
delay=$((end - start))
[ "$delay" -ge 400 ] && [ "$delay" -le 1400 ] || { echo "delay $delay ms"; exit 1; }
exit 0
