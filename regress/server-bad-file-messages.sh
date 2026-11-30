#!/bin/sh

# A client which sends a file handling message (MSG_WRITE_READY, MSG_READ,
# MSG_READ_DONE) of the wrong size is disconnected; the server does not exit.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v socat >/dev/null 2>&1 || { echo "no socat, skipped"; exit 0; }

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x20 -y5 cat || exit 1
SOCK=$($TMUX display -p '#{socket_path}')

# Build one message of the protocol (version 8) in the little endian byte
# order: msg TYPE DATALEN PRINTF-FORMAT-OF-THE-DATA.
byte() { printf '\\%03o' $(($1 & 255)); }
u16() { byte "$1"; byte $(($1 >> 8)); }
u32() { u16 "$1"; u16 $(($1 >> 16)); }
msg() { printf "$(u32 "$1")$(u16 $((16 + $2)))$(u16 0)$(u32 8)$(u32 0)$3"; }

# send NAME MESSAGE...: send the messages on one connection, then wait so the
# server can read them, and check the server is still there.
send() {
	name=$1
	shift
	( for m in "$@"; do eval "$m"; done; sleep 0.5 ) |
		socat -t0 - "UNIX-CONNECT:$SOCK" >/dev/null 2>&1
	$TMUX has-session 2>/dev/null || fail "$name: the server exited"
}

MSG_READ=301 MSG_READ_DONE=302 MSG_WRITE_READY=305

send 'WRITE_READY empty' "msg $MSG_WRITE_READY 0"
send 'WRITE_READY short' "msg $MSG_WRITE_READY 2 '\\001\\002'"
send 'WRITE_READY long' "msg $MSG_WRITE_READY 12 '\\001\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000'"
send 'READ empty' "msg $MSG_READ 0"
send 'READ short' "msg $MSG_READ 2 '\\001\\002'"
send 'READ_DONE empty' "msg $MSG_READ_DONE 0"
send 'READ_DONE short' "msg $MSG_READ_DONE 2 '\\001\\002'"
send 'READ_DONE long' "msg $MSG_READ_DONE 12 '\\001\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000'"

# Messages of the right size for a stream which does not exist are ignored.
send 'WRITE_READY unknown stream' "msg $MSG_WRITE_READY 8 '\\077\\000\\000\\000\\000\\000\\000\\000'"
send 'READ unknown stream' "msg $MSG_READ 4 '\\077\\000\\000\\000'"
send 'READ_DONE unknown stream' "msg $MSG_READ_DONE 8 '\\077\\000\\000\\000\\000\\000\\000\\000'"

# The server still works.
[ "$($TMUX list-sessions -F '#{session_windows}')" = 1 ] || fail "list-sessions"

$TMUX kill-server 2>/dev/null
exit 0
