#!/bin/sh

# A client that attaches with -CC (control mode with no echo of its own) writes the DCS start
# ESC P 1000 p, then the control lines, and ends with "%exit" and the string end ESC \. It sets the
# terminal to raw mode while it runs and puts the old mode back when it ends: "stty -a" of the
# terminal is the same before and after, and is not the same while the client runs. The terminal is
# a pane of a second server.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
DIR=$(mktemp -d) || exit 1
mkfifo "$DIR/go" || exit 1

cleanup()
{
	exec 4>&-
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# wait_for COMMAND...: wait (at most 10 s) until the command succeeds.
wait_for()
{
	n=0
	until "$@"; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "timeout: $*"
		sleep 0.1
	done
}

has_client() { [ -n "$($TMUX list-clients -F x)" ]; }
has_session_line() { grep -aq '^%session-changed' "$DIR/log"; }

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x80 -y24 -s main 'sleep 100' || fail "new-session failed"

# The terminal waits for the fifo, so that pipe-pane has the whole output of the client.
$TMUX2 new-session -d -x80 -y24 "read x <$DIR/go; stty -a >$DIR/before; $TMUX -CC attach; stty -a >$DIR/after; : >$DIR/done; sleep 100" || fail "outer new-session failed"
$TMUX2 pipe-pane -t 0 -o "cat >>$DIR/log" || fail "pipe-pane failed"
exec 4<>"$DIR/go"
echo go >&4

wait_for has_client
wait_for has_session_line
tty=$($TMUX list-clients -F '#{client_tty}')
stty -a -F "$tty" >"$DIR/during" || fail "stty failed on $tty"
cmp -s "$DIR/before" "$DIR/during" && fail "the terminal mode did not change while the client ran"

# An empty line ends a control client.
$TMUX2 send-keys -t 0 Enter || fail "send-keys failed"
wait_for test -e "$DIR/done"
cmp -s "$DIR/before" "$DIR/after" || fail "stty -a differs: $(diff "$DIR/before" "$DIR/after")"

# The begin and end lines have the time and the number of the command: not compared.
sed -e 's/^\(.*%begin\) [0-9]* [0-9]* 0/\1 T N 0/' -e 's/^%end [0-9]* [0-9]* 0/%end T N 0/' "$DIR/log" >"$DIR/got"
printf '\033P1000p%%begin T N 0\r\n%%end T N 0\r\n%%session-changed $0 main\r\n%%exit\r\n\033\\' >"$DIR/want"
cmp -s "$DIR/want" "$DIR/got" || fail "the stream is '$(od -An -c "$DIR/got")'"
exit 0
