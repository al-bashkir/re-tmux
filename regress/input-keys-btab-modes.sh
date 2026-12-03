#!/bin/sh

# Shift-Tab is sent as S-Tab (CSI 27;2;9 ~) only in extended keys mode 2. In
# mode 1 it is still the backtab sequence CSI Z.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

out=$(mktemp) || exit 1
# Bytes that the pane gets for BTab, as text, when the application sets $1.
bytes() {
	: >"$out"
	$TMUX new-window -d "printf '$1'; stty raw -echo; dd bs=1 count=4 2>/dev/null | od -An -c >$out" || exit 1
	sleep 0.5
	$TMUX send-keys -t:\$ BTab
	$TMUX send-keys -t:\$ -l 'Z'
	sleep 0.5
	tr -d '\n' <"$out" | tr -s ' '
}

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g extended-keys on || exit 1

got=$(bytes '\033[>4;1m')
[ "$got" = " 033 [ Z Z" ] || { echo "mode 1: $got"; exit 1; }
got=$(bytes '\033[>4;2m')
[ "$got" = " 033 [ 2 7" ] || { echo "mode 2: $got"; exit 1; }

$TMUX kill-server 2>/dev/null
rm -f "$out"
exit 0
