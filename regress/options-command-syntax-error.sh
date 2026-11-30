#!/bin/sh

# Setting a command option to a string that does not parse is an error and
# leaves the option unchanged. The server must not crash, whether the parser
# fails in the grammar ("syntax error") or reports its own message.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

$TMUX new -d -s s1 -x80 -y24 || exit 1
$TMUX set -g default-client-command "new-window" || exit 1
out=$($TMUX set -g default-client-command "if -x {" 2>&1)
[ $? -ne 0 ] || { echo "set did not fail"; exit 1; }
[ "$out" = "syntax error" ] || { echo "got: $out"; exit 1; }
out=$($TMUX show -gv default-client-command 2>&1)
[ "$out" = "new-window" ] || { echo "value changed: $out"; exit 1; }
# An error that the parser itself reports (not a grammar failure).
out=$($TMUX set -g default-client-command 'new-window "\400"' 2>&1)
[ "$out" = "invalid octal escape" ] || { echo "got: $out"; exit 1; }
$TMUX kill-server 2>/dev/null
exit 0
