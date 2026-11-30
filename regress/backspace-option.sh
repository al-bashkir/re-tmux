#!/bin/sh

# The backspace server option sets the byte that BSpace sends, and the
# modifiers of the key (here Meta, an escape before the byte) are kept.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

out=$(mktemp) || exit 1
# Bytes that the pane gets for a key, as hex.
bytes() {
	: >"$out"
	$TMUX new-window -d "stty raw -echo; dd bs=1 count=$2 2>/dev/null | od -An -tx1 >$out" || exit 1
	sleep 0.5
	$TMUX send-keys -t:\$ "$1"
	$TMUX send-keys -t:\$ -l 'ZZ'
	sleep 0.5
	tr -d '\n' <"$out" | sed 's/^ //'
}

$TMUX new -d -x40 -y10 cat || exit 1
[ "$(bytes BSpace 3)" = "7f 5a 5a" ] || { echo "default: $(bytes BSpace 3)"; exit 1; }

$TMUX set -g backspace C-h || exit 1
got=$(bytes BSpace 3)
[ "$got" = "08 5a 5a" ] || { echo "C-h: $got"; exit 1; }
got=$(bytes M-BSpace 4)
[ "$got" = "1b 08 5a 5a" ] || { echo "M-BSpace: $got"; exit 1; }

$TMUX kill-server 2>/dev/null
rm -f "$out"
exit 0
