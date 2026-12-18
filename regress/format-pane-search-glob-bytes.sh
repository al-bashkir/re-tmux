#!/bin/sh

# #{C:TEXT} searches the pane with the bytes of TEXT, also when they are not
# valid UTF-8 (here 0x80 and 0xe9), as tmux 3.8 does. A pane that shows the
# text that retmux prints for such bytes ("%s-invalid-utf8") is not a match.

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

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 40 -y 5 "printf 'one\n%%s-invalid-utf8\nx\n'; cat" ||
	fail "new-session failed"

# The pane has the text on its second line.
n=0
until [ "$($TMUX display-message -p -t a '#{C:invalid-utf8}')" = 2 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the pane does not show its text"
	sleep 0.1
done

bad=$(printf 'a\200b\351')
got=$($TMUX display-message -p -t a "#{C:$bad}") || fail "display-message failed"
[ "$got" = 0 ] || fail "bad bytes: got '$got', want 0"

bad=$(printf '\351')
got=$($TMUX display-message -p -t a "#{C:$bad}") || fail "display-message failed"
[ "$got" = 0 ] || fail "one byte: got '$got', want 0"

stop_server $TMUX || fail "the server does not stop"
exit 0
