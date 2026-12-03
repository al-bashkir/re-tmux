#!/bin/sh

# While a request of a pane to the terminal of the client is open, a partial
# key is held for 500 milliseconds (not escape-time): a key sequence that comes
# in two parts with a pause between them is still one key.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

GO=$(mktemp -u)
OUT=$(mktemp)
trap "rm -f $GO $OUT" 0 1 15

# The pane asks for the palette entry 201, which nobody has set (no answer, so
# the request stays open for 500 milliseconds), when the file $GO appears.
$TMUX -f/dev/null new -d -x80 -y24 \
	"while [ ! -f $GO ]; do sleep 0.05; done; printf '\033]4;201;?\033\\\\'; sleep 3" ||
	exit 1
$TMUX set -g escape-time 10
$TMUX bind -n C-Up run-shell "echo up >$OUT"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
# Wait until the client has all its answers of the terminal (the start timer),
# else it holds a partial key for 500 milliseconds anyway.
sleep 6

touch $GO
sleep 0.15
$TMUX2 send-keys -l "$(printf '\033[1;5')"
sleep 0.2
$TMUX2 send-keys -l A
sleep 1
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

[ "$(cat $OUT)" = up ] || { echo "got: $(cat $OUT)"; exit 1; }
exit 0
