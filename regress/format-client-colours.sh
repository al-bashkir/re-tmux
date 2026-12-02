#!/bin/sh

# The format client_colours gives the number of colours of the client terminal:
# 16777216 for RGB, 256, or 2, 8 or 16 from the colors capability; it is empty
# for no client. The clients run on a pty from socat, which gives no reply to
# the queries of the client (an outer tmux does, and then the client has RGB).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# The colours of a client with the given TERM and command line flags.
colours() {
	(sleep 3 | socat - "EXEC:env TERM=$1 $TEST_TMUX -f/dev/null -Ltest $2 attach,pty,setsid,ctty,rawer" >/dev/null 2>&1 &)
	sleep 1
	$TMUX list-clients -F '#{client_colours}'
	$TMUX detach-client -a 2>/dev/null
	$TMUX detach-client 2>/dev/null
	sleep 1
}

command -v socat >/dev/null || { echo "socat is needed"; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
out=$($TMUX display -p '#{client_colours}')
[ -z "$out" ] || fail "no client: '$out'"

out=$(colours screen "")
[ "$out" = 8 ] || fail "screen: '$out'"
out=$(colours xterm-16color "")
[ "$out" = 16 ] || fail "xterm-16color: '$out'"
out=$(colours screen "-T 256")
[ "$out" = 256 ] || fail "-T 256: '$out'"
out=$(colours screen "-2")
[ "$out" = 256 ] || fail "-2: '$out'"
out=$(colours screen "-T RGB")
[ "$out" = 16777216 ] || fail "-T RGB: '$out'"
out=$(colours vt100 "")
[ "$out" = 2 ] || fail "vt100: '$out'"

$TMUX kill-server 2>/dev/null
exit 0
