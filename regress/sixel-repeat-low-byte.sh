#!/bin/sh

# A sixel repeat ("!5") is followed by the byte to repeat. A byte below '?'
# (0x3f) is not a sixel data byte, and tmux 3.8 takes it as one anyway (it
# subtracts 0x3f in u_char, and the six low bits of the result are the pixels).
# The server does not exit and the pane works after it. A build that checks
# integer overflow (the debug build) used to panic at the subtraction.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# wait_for WINDOW TEXT: wait until the pane of the window shows the text.
wait_for() {
	n=0
	while ! $TMUX capture-pane -p -t "$1" 2>/dev/null | grep -q "$2"; do
		n=$((n + 1))
		$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited (repeat '$2')"
		[ $n -gt 100 ] && fail "no '$2' in the pane $1"
		sleep 0.1
	done
}

$TMUX new -d -x40 -y10 -s main 'sleep 100' || exit 1

# One window for each byte: '-' (0x2d), '#' (0x23), '$' (0x24) and ';' (0x3b).
i=0
for byte in - '#' '$' ';'; do
	i=$((i + 1))
	$TMUX new-window -d -t main:$i "printf '\\033P0;1q!5$byte\\033\\\\'; printf 'after$i\\n'; cat" ||
		fail "new-window $i"
	wait_for main:$i "after$i"
done

# The panes still work: what is typed in the last one is shown.
$TMUX send-keys -t main:$i ping Enter || fail "send-keys"
wait_for main:$i ping
$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"

$TMUX kill-server 2>/dev/null
exit 0
