#!/bin/sh

# With focus-events on, a pane that asked for focus events (CSI ? 1004 h) gets
# focus in when its window becomes the current window of an attached client that
# has focus, and focus out when its window stops being the current window.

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
# bytes FILE: the bytes of the file as text, for example 033[I033[O.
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
# wait_ready WINDOW: wait until the pane of the window has printed its marker.
wait_ready() {
	n=0
	while [ "$($TMUX capture-pane -p -t "$1" | tr -d ' \n')" != ready ]; do
		[ $n -lt 100 ] || fail "window $1 is not ready"
		sleep 0.1
		n=$((n + 1))
	done
}

# Each pane turns focus reporting on, then reads everything from its tty.
$TMUX new -d -x80 -y24 -n w0 "printf '\033[?1004h'; stty raw -echo; echo ready; cat >$OUT0" || exit 1
$TMUX new-window -d -n w1 "printf '\033[?1004h'; stty raw -echo; echo ready; cat >$OUT1" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g focus-events on || exit 1
wait_ready :0
wait_ready :1

$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
while [ -z "$($TMUX list-clients -F x)" ]; do
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
	n=$((n + 1))
done
# Focus in for the client (ESC [ I from the outer terminal), sent again until
# the client has taken it: the key is lost while the client starts.
n=0
while [ "$($TMUX list-clients -F '#{?#{m:*focused*,#{client_flags}},yes,no}')" != yes ]; do
	[ $n -lt 100 ] || fail "the client has no focus"
	$TMUX2 send-keys -H 1b 5b 49
	sleep 0.1
	n=$((n + 1))
done
wait_bytes $OUT0 '033[I'
[ -z "$(bytes $OUT1)" ] || fail "w1 before select-window: $(bytes $OUT1)"

# select-window: focus out for the old window, focus in for the new one.
$TMUX select-window -t :1 || fail "select-window :1"
wait_bytes $OUT0 '033[I033[O'
wait_bytes $OUT1 '033[I'
$TMUX select-window -t :0 || fail "select-window :0"
wait_bytes $OUT0 '033[I033[O033[I'
wait_bytes $OUT1 '033[I033[O'

# last-window goes the same way.
$TMUX last-window || fail "last-window"
wait_bytes $OUT0 '033[I033[O033[I033[O'
wait_bytes $OUT1 '033[I033[O033[I'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
