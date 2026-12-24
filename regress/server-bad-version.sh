#!/bin/sh
# Fails on tmux 3.8 on purpose: its server does not greet a new client

# The server greets each new client with one message MSG_HELLO (type 13). A client which sends a
# message with another protocol version then gets one message MSG_VERSION (type 12, no data, with
# the protocol version of the server in the peer id) and the server closes the connection. The
# server keeps running and still serves other clients. A message of the type MSG_VERSION is the
# one type that the server does not check.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX="$TEST_TMUX -f/dev/null -S $DIR/sock"

cleanup()
{
	stop_server $TMUX
	cd /
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

command -v socat >/dev/null 2>&1 || { echo "no socat, skipped"; exit 0; }

stop_server $TMUX
$TMUX new-session -d -x20 -y5 cat || fail "new-session failed"

# Build one message of the protocol (version 8) in the little endian byte order: msg TYPE VERSION.
byte() { printf '\\%03o' $(($1 & 255)); }
u16() { byte "$1"; byte $(($1 >> 8)); }
u32() { u16 "$1"; u16 $(($1 >> 16)); }
msg() { printf "$(u32 "$1")$(u16 16)$(u16 0)$(u32 "$2")$(u32 0)"; }

MSG_IDENTIFY_DONE=106 MSG_VERSION=12

# send NAME TYPE VERSION: send one message and then end the sending side; socat waits at most
# 8 s after that for the server to close the connection. Check that it did (it took less than
# 6 s), and the first 12 bytes of the two messages that came: the type 13 and then 12, the length
# 16, the flags 0 and the version 8.
header() { od -An -tx1 -j"$1" -N12 "$DIR/out" | tr -d ' \n'; }
HELLO=0d0000001000000008000000
send()
{
	name=$1
	start=$(date +%s)
	msg "$2" "$3" | timeout 20 socat -t8 - "UNIX-CONNECT:$DIR/sock" >"$DIR/out" 2>/dev/null
	[ $(($(date +%s) - start)) -lt 6 ] || fail "$name: the server did not close the connection"
	got=$(header 0)
	[ "$got" = "$HELLO" ] || fail "$name: the greeting is [$got]"
	got=$(header 16)
	[ "$got" = "0c000000100000000800""0000" ] || fail "$name: got [$got]"
	[ "$(wc -c <"$DIR/out")" -eq 32 ] || fail "$name: not two messages of 16 bytes"
	$TMUX has-session 2>/dev/null || fail "$name: the server exited"
}

send 'other version' $MSG_IDENTIFY_DONE 7
send 'version 0' $MSG_IDENTIFY_DONE 0
send 'version 255' $MSG_IDENTIFY_DONE 255

# A message of the type MSG_VERSION is not checked: no answer, only the greeting.
msg $MSG_VERSION 7 | timeout 20 socat -t1 - "UNIX-CONNECT:$DIR/sock" >"$DIR/out" 2>/dev/null
[ "$(header 0)" = "$HELLO" ] || fail "MSG_VERSION: no greeting"
[ "$(wc -c <"$DIR/out")" -eq 16 ] || fail "MSG_VERSION got an answer"
$TMUX has-session 2>/dev/null || fail "MSG_VERSION: the server exited"

# The server still works.
[ "$($TMUX list-sessions -F '#{session_windows}')" = 1 ] || fail "list-sessions"
exit 0
