#!/bin/sh

# An SGR mouse sequence from the terminal with a very long number must not
# crash the server: the numbers wrap as the unsigned ints of C do (a debug
# build used to panic on the overflow).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
for seq in '[<99999999999;1;1M' '[<0;99999999999;1M' '[<0;1;99999999999M'; do
	$TMUX2 send-keys -l "$(printf '\033')$seq"
done
sleep 1
$TMUX has 2>/dev/null
rc=$?

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ $rc -eq 0 ] || { echo "server died"; exit 1; }
exit 0
