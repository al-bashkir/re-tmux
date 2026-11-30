#!/bin/sh

# A quoted "~/file" given to a command that the server runs for an attached
# client is relative to the home directory, not to the current directory.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15
mkdir $D/home $D/cwd || exit 1
echo "home" >$D/home/buf.txt
echo "cwd" >$D/cwd/buf.txt
cd $D/cwd || exit 1

HOME=$D/home $TMUX2 new -d -x40 -y10 cat || exit 1
$TMUX2 bind -n a load-buffer '~/buf.txt' || exit 1
$TMUX new -d -x40 -y10 "$TMUX2 attach" || exit 1
sleep 1
$TMUX send-keys a
sleep 1
got=$($TMUX2 show-buffer 2>&1)
[ "$got" = home ] || {
	echo "buffer: '$got'"
	exit 1
}

exit 0
