#!/bin/sh

# Fails on tmux 3.8 on purpose: it has no Kitty images.
# A placement ID without an image ID is forgotten for the whole transfer: a
# later chunk that names an image gets a reply without it.

PATH=/bin:/usr/bin
TERM=screen
export TERM
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap 'rm -f $OUT; $TMUX kill-server 2>/dev/null' 0

$TMUX new-session -d "stty raw -echo
	printf '\033_Gp=2,m=1;AAAA\033\\\\\033_Gi=2;!\033\\\\'
	dd bs=1 count=16 2>/dev/null >$OUT
	sleep 30" || exit 1

i=0
while [ "$(wc -c <$OUT)" -lt 16 ] && [ $i -lt 50 ]; do
	sleep 0.1
	i=$((i + 1))
done

[ "$(cat $OUT)" = "$(printf '\033_Gi=2;EINVAL\033\\')" ] || exit 1
exit 0
