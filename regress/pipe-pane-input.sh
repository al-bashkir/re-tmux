#!/bin/sh

# pipe-pane -I sends the output of the command to the pane as input. The pipe
# is closed when the command ends (#{pane_pipe} goes back to 0) and when
# pipe-pane has no command; -o closes a pipe that is open and opens none;
# -I with -O (or -O alone) opens a pipe that also reads the output of the
# pane. A bad target or argument gives the error of the command.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# shows WANT: wait (at most 5 s) until the text of the pane is WANT (the lines
# that are not empty).
shows()
{
	n=0
	while :; do
		got=$($TMUX capture-pane -p -t t:0 | grep -v '^$' | tr '\n' ' ')
		[ "$got" = "$1" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "pane shows '$got', want '$1'"
		sleep 0.1
	done
}

# piped WANT: wait (at most 5 s) until #{pane_pipe} is WANT.
piped()
{
	n=0
	while :; do
		got=$($TMUX display-message -p -t t:0 '#{pane_pipe}')
		[ "$got" = "$1" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "pane_pipe is '$got', want '$1'"
		sleep 0.1
	done
}

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# The pane does not echo, so the text of the pane is what cat writes.
$TMUX new-session -d -x 80 -y 24 -s t "stty -echo; echo ready; cat" || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
shows 'ready '
piped 0

# The command ends: its output is in the pane, and the pipe is closed.
$TMUX pipe-pane -I -t t:0 'printf "hello\n"' || fail "pipe-pane -I failed"
shows 'ready hello '
piped 0

# A command that goes on: the pipe is open until it is closed.
$TMUX pipe-pane -I -t t:0 'printf "two\n"; sleep 100' || fail "pipe-pane -I 2 failed"
shows 'ready hello two '
piped 1

# -o with a pipe open closes it and does not run the command.
$TMUX pipe-pane -I -o -t t:0 'printf "three\n"' || fail "pipe-pane -o failed"
piped 0

# pipe-pane with no command closes a pipe too (and it is not an error if there
# is none); -o opens a pipe if there is none.
$TMUX pipe-pane -t t:0 || fail "pipe-pane close failed"
piped 0
$TMUX pipe-pane -I -o -t t:0 'printf "four\n"' || fail "pipe-pane -I -o failed"
shows 'ready hello two four '
piped 0

# -O alone reads the output of the pane (the pipe stays open), and -I -O does
# both: the first command writes into the pane.
$TMUX pipe-pane -O -t t:0 'cat >/dev/null' || fail "pipe-pane -O failed"
piped 1
$TMUX pipe-pane -I -O -t t:0 'printf "five\n"; cat >/dev/null' || fail "pipe-pane -I -O failed"
shows 'ready hello two four five '
piped 1
$TMUX pipe-pane -t t:0 || fail "pipe-pane close failed"
piped 0

# A command that ends with an error status closes the pipe too.
$TMUX pipe-pane -I -t t:0 'exit 3' || fail "pipe-pane -I exit failed"
piped 0

# More lines than the pane shows (and fewer bytes than the terminal holds
# before cat reads them): the last one is in the pane.
$TMUX pipe-pane -I -t t:0 'seq 1 200' || fail "pipe-pane -I seq failed"
n=0
until [ "$($TMUX capture-pane -p -t t:0 | grep -v '^$' | tail -n 1)" = 200 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the last line is not 200: $($TMUX capture-pane -p -t t:0 | grep -v '^$' | tail -n 4 | tr '\n' ' ')"
	sleep 0.1
done
piped 0

# A pane that is the target by its ID.
$TMUX pipe-pane -I -t %0 'printf "six\n"' || fail "pipe-pane -t %0 failed"
n=0
until [ "$($TMUX capture-pane -p -t t:0 | grep -v '^$' | tail -n 1)" = six ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "six is not the last line"
	sleep 0.1
done

# Errors.
want="can't find pane: 99"
[ "$(err pipe-pane -I -t 99 x)" = "$want" ] || fail "bad target: '$(err pipe-pane -I -t 99 x)'"
want="command pipe-pane: unknown flag -x"
[ "$(err pipe-pane -x)" = "$want" ] || fail "bad flag: '$(err pipe-pane -x)'"
want="command pipe-pane: too many arguments (need at most 1)"
[ "$(err pipe-pane -I a b)" = "$want" ] || fail "arguments: '$(err pipe-pane -I a b)'"

exit 0
