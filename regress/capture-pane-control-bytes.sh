#!/bin/sh

# capture-pane -p gives a control client the bytes as they are. With -P the
# bytes are the part of an escape sequence that the parser has not finished,
# and they can be bytes that are not valid UTF-8: the control client gets them
# unchanged.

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

# The pane has the start of an OSC string with a byte that is not UTF-8.
$TMUX new-session -d -x 20 -y 3 -s c 'printf "\033]0;x\377y"; sleep 100' || fail "new-session failed"
$TMUX new-session -d -x 20 -y 3 -s d "sleep 100" || fail "new-session d failed"

# Wait until the parser has the bytes.
n=0
until [ "$($TMUX capture-pane -p -P -t c | od -An -tx1 | tr -d ' \n')" = '1b5d303b78ff790a' ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the parser of the pane has not the bytes"
	sleep 0.1
done

# reply COMMAND: the lines of the reply of a control client to a command, as hex.
# The reply of the attach has the flag 0 in its %begin line, and a command has 1.
reply()
{
	(printf '%s\n' "$1"; sleep 1) | $TMUX -C attach -t d |
		sed -n -e '/^%begin [0-9]* [0-9]* 1$/,/^%end/p' | sed -e '1d' -e '$d' |
		od -An -tx1 | tr -d ' \n'
}

got=$(reply 'capture-pane -p -P -t c:0')
[ "$got" = '1b5d303b78ff790a' ] || fail "-P: got '$got'"

exit 0
