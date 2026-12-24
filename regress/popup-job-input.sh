#!/bin/sh

# Fails on tmux 3.8 on purpose: display-popup is a pane after tmux 3.8, and its command returns when the program ends.
#
# The keys, the paste and the mouse events that a client sends while it has a
# popup go to the program of the popup (the mouse events with the place made
# relative to the popup). Escape and C-c close a popup that has no -E, and go
# to the program when the popup has -E. The popup is found by the text that
# the program writes on the outer screen.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX2 capture-pane -p; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send a mouse event ($1 is the button code, $2 M or m, then column and row) as
# SGR sequence to the client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf '\033[<%s;%s;%s%s' $1 $3 $4 $2)"; sleep 0.3; }
# wait_screen TEXT: wait (at most 5 s) until TEXT is on the outer screen.
wait_screen() {
	n=0
	until $TMUX2 capture-pane -p | grep -qF -- "$1"; do
		n=$((n + 1))
		[ $n -lt 50 ] || fail "no '$1' on the screen"
		sleep 0.1
	done
}
# wait_pid PID: wait (at most 5 s) until the process has ended.
wait_pid() {
	n=0
	while kill -0 $1 2>/dev/null; do
		n=$((n + 1))
		[ $n -lt 50 ] || fail "the popup did not close"
		sleep 0.1
	done
}

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -s escape-time 0 || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# The program has a raw pty, asks for bracketed paste and for SGR mouse events,
# and writes what it reads with the control characters made visible. The
# command waits for the popup to close.
$TMUX display-popup -x 2 -y 12 -w 76 -h 8 -E "stty raw -echo; printf '\\033[?2004h\\033[?1000h\\033[?1006h'; exec cat -v" &
pid=$!
sleep 1

# Printable keys, and a key that is a control character.
$TMUX2 send-keys -l "abc"
wait_screen "abc"
$TMUX2 send-keys Enter
wait_screen "abc^M"

# The paste has its brackets, as the program asked.
$TMUX2 send-keys -l "$(printf '\033[200~xyz\033[201~')"
wait_screen "^[[200~xyz^[[201~"

# A click: the column and the row are relative to the inside of the popup.
mouse 0 M 20 8
mouse 0 m 20 8
wait_screen "^[[<0;17;3M^[[<0;17;3m"

# Escape and C-c go to the program, as the popup has -E.
$TMUX2 send-keys Escape
wait_screen "^[[<0;17;3m^["
$TMUX2 send-keys C-c
wait_screen "^[[<0;17;3m^[^C"
kill -0 $pid 2>/dev/null || fail "the popup closed"

# display-popup -C closes the popup, and the command that opened it returns.
$TMUX display-popup -C -c "$($TMUX list-clients -F '#{client_name}')" || fail "display-popup -C"
wait_pid $pid

# A popup with no -E gets Escape and C-c itself: it closes at once.
$TMUX display-popup -x 2 -y 12 -w 76 -h 8 "stty raw -echo; echo running; sleep 100" &
pid=$!
wait_screen "running"
$TMUX2 send-keys Escape
wait_pid $pid
$TMUX display-popup -x 2 -y 12 -w 76 -h 8 "stty raw -echo; echo running; sleep 100" &
pid=$!
wait_screen "running"
$TMUX2 send-keys C-c
wait_pid $pid

# A popup with -E and a program that has ended is closed already; one with no
# -E stays when its command has returned, and then Escape closes it.
$TMUX display-popup -x 2 -y 12 -w 76 -h 8 "echo ended" &
pid=$!
wait_screen "ended"
wait_pid $pid
sleep 0.5
wait_screen "ended"
$TMUX2 send-keys Escape
n=0
while $TMUX2 capture-pane -p | grep -qF ended; do
	n=$((n + 1))
	[ $n -lt 50 ] || fail "Escape did not close the popup"
	sleep 0.1
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
