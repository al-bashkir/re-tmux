#!/bin/sh

# The name of the shell of a pane keeps its bytes when they are not valid UTF-8 (here 0x80 and
# 0xe9), as in tmux 3.8: $0 of a login shell is "-NAME" and $0 of a shell that runs a command is
# "NAME". The format pane_current_command of that shell is empty, as the name is not valid UTF-8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
HOME="$DIR"
export TMUX_TMPDIR HOME
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# wait_file FILE: wait (at most 10 s) until the file has a line.
wait_file()
{
	n=0
	while [ ! -s "$1" ]; do
		n=$((n + 1))
		[ $n -le 100 ] || return 1
		sleep 0.1
	done
}

# check NAME BYTE COMMAND: a shell with the byte in its name, and its pane_current_command.
check()
{
	name="$2"sh
	sh="$DIR/$name"
	ln -s /bin/sh "$sh" || exit 1
	rm -f "$DIR/out1" "$DIR/out2"

	stop_server $TMUX
	SHELL="$sh" $TMUX new-session -d -s t -x 80 -y 24 \; set -g default-shell "$sh" || fail "$1: new-session failed"

	# A shell that runs a command.
	$TMUX new-window -d -t t "echo \$0 >$DIR/out1; sleep 100" || fail "$1: new-window failed"
	wait_file "$DIR/out1" || fail "$1: no output of the shell with a command"
	printf '%s\n' "$name" >"$DIR/want"
	cmp -s "$DIR/want" "$DIR/out1" || fail "$1: \$0 with a command: '$(cat -v "$DIR/out1")'"

	# A login shell.
	$TMUX new-window -d -t t || fail "$1: new-window failed, login"
	$TMUX send-keys -t t:2 "echo \$0 >$DIR/out2" Enter
	wait_file "$DIR/out2" || fail "$1: no output of the login shell"
	printf '%s\n' "-$name" >"$DIR/want"
	cmp -s "$DIR/want" "$DIR/out2" || fail "$1: \$0 of a login shell: '$(cat -v "$DIR/out2")'"

	got=$($TMUX display-message -p -t t:2 '[#{pane_current_command}]')
	[ "$got" = "[$3]" ] || fail "$1: pane_current_command: '$(printf '%s' "$got" | cat -v)'"
	rm -f "$sh"
}

check ascii a ash
check 200 "$(printf '\200')" ""
check 351 "$(printf '\351')" ""
exit 0
