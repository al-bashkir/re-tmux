#!/bin/sh

# command-prompt with a command list in braces puts the reply in the place of
# %1 and keeps its bytes, also when they are not valid UTF-8 (here 0x80 and
# 0xe9). The commands set an option, and the option is read back as bytes.
# This is as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup EXIT

# bytes TEXT: the text and the new line that show-options prints, as the output of od -c.
bytes() { printf '%s\n' "$1" | od -An -c | tr -s ' ' | tr -d '\n'; }

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
# The command needs a target client: one runs in an outer server.
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# t NAME REPLY: open a prompt with REPLY as its text, accept it, and wait for
# the option that the commands in braces set.
t()
{
	$TMUX set-option -gu @got
	$TMUX set-option -g @init "$2" || fail "$1: set-option failed"
	# Braces make a command list only in the text of a command, not in the words of the command line.
	printf '%s\n' "command-prompt -b -t $C -I '#{@init}' { set-option -g @got \"%1\" }" |
		$TMUX source-file - || fail "$1: command-prompt failed"
	$TMUX send-keys -K -c "$C" Enter || fail "$1: no Enter"
	n=0
	until [ -n "$($TMUX show-options -gqv @got)" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the option was not set"
		sleep 0.1
	done
	got=$($TMUX show-options -gqv @got | od -An -c | tr -s ' ' | tr -d '\n')
	[ "$got" = "$(bytes "$2")" ] || fail "$1: got '$got', want '$(bytes "$2")'"
}

t ascii 'abc'
t 351 "x$(printf '\351')y"
t 200 "x$(printf '\200')y"
exit 0
