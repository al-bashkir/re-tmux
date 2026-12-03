#!/bin/sh

# A palette query (OSC 4 with ?) is answered for any entry of the palette,
# with the index in the reply, and several queries in one sequence are all
# answered.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

# Set entries 200 and 201 and query them in one sequence. The two replies are
# 28 bytes each.
$TMUX -f/dev/null new -d -x80 -y24 \
	"stty raw -echo; printf '\033]4;200;rgb:10/20/30;201;rgb:40/50/60\033\\\\\033]4;200;?;201;?\033\\\\'; dd bs=1 count=56 of=$OUT 2>/dev/null" ||
	exit 1
sleep 2
$TMUX kill-server 2>/dev/null

want=$(printf '\033]4;200;rgb:1010/2020/3030\033\\\033]4;201;rgb:4040/5050/6060\033\\')
got=$(cat "$OUT")
[ "$got" = "$want" ] || { echo "got:"; od -c "$OUT"; exit 1; }
exit 0
