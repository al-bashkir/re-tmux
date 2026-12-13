#!/bin/sh

# A new session gets the terminal settings of its client, and a new pane gets the
# control characters of them (all of them, not only the first): a client terminal
# with the quit character C-y gives a pane with the quit character C-y.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null
TMUX2="$TEST_TMUX -Ltest2"
$TMUX2 kill-server 2>/dev/null

TMP=$(mktemp)
trap "rm -f $TMP" 0 1 15

$TMUX -f/dev/null new -d "stty quit ^Y; $TMUX2 -f/dev/null new 'stty -a >$TMP; sleep 30'" || exit 1
n=0
while [ $n -lt 100 ] && ! grep -q "quit = " "$TMP" 2>/dev/null; do
	sleep 0.1
	n=$((n + 1))
done

got=$(grep -o "quit = [^;]*" "$TMP")
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$got" = "quit = ^Y" ] || { echo "quit character of the pane -> '$got'"; exit 1; }
exit 0
