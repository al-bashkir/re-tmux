#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 does not escape DEL.

# capture-pane -P -C shows the bytes that the parser has not finished and that
# are not printable, and the backslash, as \NNN. A byte of 128 or more is not
# printable: tmux 3.8 shows \377 for a byte of 255 (it compares a signed char).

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

# The pane has the start of an OSC string with a byte of 255, a backslash, a
# byte of 128 and DEL.
$TMUX new-session -d -x 20 -y 3 -s c 'printf "\033]0;x\377y\\\\\200\177"; sleep 100' || fail "new-session failed"

# hex ARGS...: the output of capture-pane, as hex.
hex()
{
	$TMUX capture-pane -p "$@" -t c | od -An -tx1 | tr -d ' \n'
}

# Wait until the parser has the bytes.
n=0
until [ "$(hex -P)" = '1b5d303b78ff795c807f0a' ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the parser of the pane has not the bytes: '$(hex -P)'"
	sleep 0.1
done

# The text is \033]0;x\377y\134\200\177 and a newline.
got=$(hex -P -C)
[ "$got" = '5c3033335d303b785c333737795c3133345c3230305c3137370a' ] || fail "-P -C: got '$got'"

exit 0
