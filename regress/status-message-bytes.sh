#!/bin/sh

# A status message that has bytes that are not valid UTF-8 (the bytes \200 and
# \351) is drawn as tmux 3.8 draws it: a byte that is not a character is left
# out. It does not become the replacement character, and it does not become the
# text "%s-invalid-utf8". This is checked for a message that keeps its styles
# (display-message) and for one that does not (the error of a command that a key
# runs).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 60 -y 5 cat || fail "new-session failed"
$TMUX set -g status-interval 0 || fail "set status-interval failed"
$TMUX set -g display-time 30000 || fail "set display-time failed"
$TMUX2 new-session -d -s o -x 60 -y 5 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
CL=$($TMUX list-clients -F '#{client_name}')

# text: the status line (the last row of the outer pane) with no space at the
# start and the end.
text() { $TMUX2 capture-pane -p -t o | sed -n '5p' | sed -e 's/^ *//' -e 's/ *$//'; }

# wait_for NAME WANT: the status line shows WANT (wait at most 5 s).
wait_for()
{
	n=0
	while [ "$(text)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the status line is '$(text)', want '$2'"
		sleep 0.1
	done
}

# clear: remove the message with a key (the key does nothing else), and wait
# until the line shows the window list again.
clear_message()
{
	$TMUX2 send-keys -t o Escape
	n=0
	while [ "$(text)" = "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the message does not go"
		sleep 0.1
	done
}

# display-message keeps the styles of the message.
check_display()
{
	$TMUX display-message -c "$CL" "m$3" || fail "$1: display-message failed"
	wait_for "display-message $1" "$2"
	clear_message "$2"
}

# The error of a command that a key runs has no styles. The bytes are in the
# name of the target.
$TMUX bind -n F7 select-pane -t "$(printf 'x\200y')" || fail "bind F7 failed"
$TMUX bind -n F8 select-pane -t "$(printf 'x\351y')" || fail "bind F8 failed"
check_key()
{
	$TMUX2 send-keys -t o "$3" || fail "$1: send-keys failed"
	wait_for "key $1" "$2"
	clear_message "$2"
}

check_display "ascii" "mxay" "$(printf 'xay')"
check_display "200" "mxy" "$(printf 'x\200y')"
check_display "351" "mxy" "$(printf 'x\351y')"
check_display "351 at the end" "mxy" "$(printf 'xy\351')"
check_key "200" "Can't find pane: xy" F7
check_key "351" "Can't find pane: xy" F8

stop_server $TMUX2 || fail "the outer server does not stop"
stop_server $TMUX || fail "the server does not stop"
exit 0
