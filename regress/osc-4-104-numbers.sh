#!/bin/sh

# The palette numbers of OSC 4 and OSC 104 are read as C strtol reads them:
# white space and a sign before the number are allowed, a number out of range
# ends the sequence, and OSC 104 resets the entries that it names and stops at
# the first bad one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

# Entries 200 and 201 are set (the second with a sign, the first after a
# space). The entry -1 is out of range, so the entry 202 after it is not set.
# Both set entries are queried (2 replies of 28 bytes). OSC 104 resets the
# entry 200 only, so the query of 201 is answered (28 bytes). OSC 104 resets 201
# and stops at the bad word after it. The last queries (201 and 202) are not
# answered because no entry is set, so the pane gets no more bytes.
$TMUX -f/dev/null new -d -x80 -y24 \
	"stty raw -echo; printf '\033]4; 200;rgb:10/20/30;+201;rgb:40/50/60;-1;rgb:01/02/03;202;rgb:70/80/90\033\\\\\033]4;200;?;201;?\033\\\\\033]104;200\033\\\\\033]4;201;?\033\\\\\033]104;+201;x\033\\\\\033]4;201;?;202;?\033\\\\'; dd bs=1 count=84 of=$OUT 2>/dev/null" ||
	exit 1
sleep 2
$TMUX kill-server 2>/dev/null

want=$(printf '\033]4;200;rgb:1010/2020/3030\033\\\033]4;201;rgb:4040/5050/6060\033\\\033]4;201;rgb:4040/5050/6060\033\\')
got=$(cat "$OUT")
[ "$got" = "$want" ] || { echo "got:"; od -c "$OUT"; exit 1; }
exit 0
