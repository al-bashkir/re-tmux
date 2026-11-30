#!/bin/sh

# OSC 10 sets the foreground colour of the pane and OSC 10 ? reports it, also
# after an earlier report.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

$TMUX new -d -x40 -y10 "stty raw -echo; printf '\033]10;?\007'; sleep 1; printf '\033]10;rgb:ff/00/00\007\033]10;?\007'; cat >$OUT" || exit 1
sleep 3
$TMUX kill-server 2>/dev/null
got=$(tail -c 24 "$OUT" | od -An -c | tr -s ' ' | tr -d '\n')
want=$(printf '\033]10;rgb:ffff/0000/0000\007' | od -An -c | tr -s ' ' | tr -d '\n')
[ "$got" = "$want" ] || { od -c "$OUT"; exit 1; }
exit 0
