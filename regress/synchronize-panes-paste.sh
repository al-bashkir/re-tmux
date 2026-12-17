#!/bin/sh

# With synchronize-panes on, a bracketed paste from the terminal goes to the
# active pane and to the other panes of the window that asked for bracketed
# paste. With the option off, it goes to the active pane only.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT0=$(mktemp)
OUT1=$(mktemp)
trap "rm -f $OUT0 $OUT1" 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# bytes FILE: the bytes of the file as text.
bytes() { od -An -c "$1" | tr -d ' \n'; }
# wait_bytes FILE WANT: wait (at most 10 s) until the file has the bytes WANT.
wait_bytes() {
	n=0
	while [ "$(bytes "$1")" != "$2" ]; do
		[ $n -lt 100 ] || fail "$1: '$(bytes "$1")' (wanted '$2')"
		sleep 0.1
		n=$((n + 1))
	done
}
# wait_ready PANE: wait until the pane has printed its marker.
wait_ready() {
	n=0
	while [ "$($TMUX capture-pane -p -t "$1" | tr -d ' \n')" != ready ]; do
		[ $n -lt 100 ] || fail "pane $1 is not ready"
		sleep 0.1
		n=$((n + 1))
	done
}

# Each pane asks for bracketed paste, then reads everything from its tty.
$TMUX new -d -x80 -y24 "printf '\033[?2004h'; stty raw -echo; echo ready; cat >$OUT0" || exit 1
$TMUX split-window -d "printf '\033[?2004h'; stty raw -echo; echo ready; cat >$OUT1" || exit 1
$TMUX set -g status off || exit 1
$TMUX select-pane -t 0 || exit 1
wait_ready 0
wait_ready 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
while [ -z "$($TMUX list-clients -F x)" ]; do
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
	n=$((n + 1))
done

# Off: the paste goes to the active pane (0) only. A copy in pane 1 shows at the
# last check, which wants exactly the second paste there.
$TMUX2 set-buffer abc || exit 1
$TMUX2 paste-buffer -p || exit 1
wait_bytes $OUT0 '033[200~abc033[201~'
[ -z "$(bytes $OUT1)" ] || fail "off, pane 1: $(bytes $OUT1)"

# On: both panes read the paste.
$TMUX setw synchronize-panes on || fail "synchronize-panes on"
$TMUX2 set-buffer xyz || exit 1
$TMUX2 paste-buffer -p || exit 1
wait_bytes $OUT0 '033[200~abc033[201~033[200~xyz033[201~'
wait_bytes $OUT1 '033[200~xyz033[201~'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
