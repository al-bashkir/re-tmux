#!/bin/sh

# command-prompt -l does not split the prompts and inputs at commas.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
# The keys of the test reach the client of the inner server through this one.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX command-prompt -b -l -p 'one,two:' -I 'a,b' "set -g @r '%1'" || fail "command-prompt"
sleep 0.5
# The prompt is on the last row, with the input after it.
last=$($TMUX2 capture-pane -p | grep -v '^$' | tail -1)
case "$last" in
"one,two:"*"a,b"*) ;;
*) fail "prompt: '$last'" ;;
esac
$TMUX2 send-keys -l X
$TMUX2 send-keys Enter
sleep 0.5
[ "$($TMUX show -gv @r)" = "a,bX" ] || fail "result: '$($TMUX show -gv @r)'"

# Without -l the prompt is split in two, and the first answer opens the second.
$TMUX command-prompt -b -p 'one,two' -I 'a,b' "set -g @r '%1-%2'" || fail "command-prompt 2"
sleep 0.5
$TMUX2 send-keys Enter
sleep 0.5
$TMUX2 send-keys Enter
sleep 0.5
[ "$($TMUX show -gv @r)" = "a-b" ] || fail "split: '$($TMUX show -gv @r)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
