#!/bin/sh

# The backspace server option may be any Ctrl key from C-@ to C-_ (the byte is
# the key minus 0x40) or C-? (0x7f), not only C-a to C-z.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

out=$(mktemp) || exit 1
trap "rm -f $out; $TMUX kill-server 2>/dev/null" 0 1 15
# Bytes that the pane gets for a key, as hex.
bytes() {
	: >"$out"
	$TMUX new-window -d "stty raw -echo; dd bs=1 count=3 2>/dev/null | od -An -tx1 >$out" || exit 1
	sleep 0.5
	$TMUX send-keys -t:\$ "$1"
	$TMUX send-keys -t:\$ -l 'ZZ'
	sleep 0.5
	tr -d '\n' <"$out" | sed 's/^ //'
}

$TMUX new -d -x40 -y10 cat || exit 1
# value expected-byte
for t in 'C-?:7f' 'C-[:1b' 'C-]:1d' 'C-^:1e' 'C-_:1f' 'C-a:01' 'C-z:1a' 'C-h:08'; do
	value=${t%:*}
	want=${t#*:}
	$TMUX set -g backspace "$value" || exit 1
	got=$(bytes BSpace)
	[ "$got" = "$want 5a 5a" ] || { echo "$value: '$got'"; exit 1; }
done

exit 0
