#!/bin/sh

# The text that a command prints for an attached client (a key binding with
# display-message -p or run-shell) goes into the view mode of the pane through
# the input parser. A byte that is not valid UTF-8 shows as the replacement
# character (U+FFFD), as in tmux 3.8. It does not show as the text
# "%s-invalid-utf8".

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

fffd=$(printf '\357\277\275')
$TMUX bind -n F1 display-message -p "$(printf 'a\377b')" || fail "bind F1"
$TMUX bind -n F2 run-shell "printf 'x\\200y\\n'" || fail "bind F2"
$TMUX bind -n F3 display-message -p "$(printf 'p\303q\342\202r')" || fail "bind F3"

# key WANT: press the key and wait (at most 5 s) until the first line of the
# view mode of the pane is WANT.
key()
{
	$TMUX2 send-keys "$1"
	n=0
	while :; do
		got=$($TMUX capture-pane -p -M -t 0 | head -n 1)
		[ "$got" = "$2" ] && break
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: got '$got', want '$2'"
		sleep 0.1
	done
	$TMUX send-keys -t 0 -X cancel || fail "cancel failed"
}

key F1 "a${fffd}b"
key F2 "x${fffd}y"
key F3 "p${fffd}q${fffd}r"

$TMUX has-session || fail "the server stopped"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
