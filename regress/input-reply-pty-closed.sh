#!/bin/sh

# Fails on tmux 3.8 on purpose: the parser keeps the freed event of the pane (use after free), and the server of 3.8 dies when the reply is written.
# A reply to a pane that waits behind a request to the terminal is sent when
# the request is too old (500 milliseconds). If the pane has exited by then
# (remain-on-exit keeps the pane and its parser, but its pty is closed), there
# is nothing to write to: the reply is dropped and the server goes on.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

# The pane asks for the entry 201, which nobody has set (so no answer), then for
# the status (this reply waits behind the request), and exits.
$TMUX new -d -x80 -y24 \
	"stty raw -echo; sleep 2; printf '\033]4;201;?\033\\\\\033[5n'" || exit 1
$TMUX set -g remain-on-exit on || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1

# Wait until the pane is dead, then until the request is too old.
n=0
while [ "$($TMUX display -p '#{pane_dead}' 2>/dev/null)" != 1 ]; do
	n=$((n + 1))
	[ $n -le 100 ] || { echo "the pane did not die"; exit 1; }
	sleep 0.1
done
sleep 2

# The server is still there, and the pane is still dead.
dead=$($TMUX display -p '#{pane_dead}' 2>/dev/null)
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$dead" = 1 ] || { echo "dead: '$dead'"; exit 1; }
exit 0
