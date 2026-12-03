#!/bin/sh

# A client which sends a malformed or unknown message to the server is
# disconnected, and the server keeps running and still serves other clients.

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

MSG_IDENTIFY_FLAGS=100 MSG_IDENTIFY_TERM=101 MSG_IDENTIFY_DONE=106
MSG_COMMAND=200 MSG_EXITING=205 MSG_RESIZE=208 MSG_SHELL=209 MSG_WAKEUP=216

send 'unknown type' 'msg 4000 0'
send 'RESIZE with data' "msg $MSG_RESIZE 4 '\\001\\002\\003\\004'"
send 'EXITING with data' "msg $MSG_EXITING 4 '\\001\\002\\003\\004'"
send 'WAKEUP with data' "msg $MSG_WAKEUP 4 '\\001\\002\\003\\004'"
send 'SHELL with data' "msg $MSG_SHELL 4 '\\001\\002\\003\\004'"
send 'COMMAND too short' "msg $MSG_COMMAND 2 '\\001\\002'"
# argc 1, the string has no NUL.
send 'COMMAND string' "msg $MSG_COMMAND 6 '\\001\\000\\000\\000xy'"
# argc 2, but only one string: the argument vector is freed once.
send 'COMMAND missing argument' "msg $MSG_COMMAND 6 '\\002\\000\\000\\000a\\000'"
# argc 1, no string at all.
send 'COMMAND no string' "msg $MSG_COMMAND 4 '\\001\\000\\000\\000'"
send 'IDENTIFY_FLAGS size' "msg $MSG_IDENTIFY_FLAGS 1 '\\001'"
send 'IDENTIFY_TERM string' "msg $MSG_IDENTIFY_TERM 2 'xy'"
send 'IDENTIFY_DONE twice' "msg $MSG_IDENTIFY_DONE 0" "msg $MSG_IDENTIFY_DONE 0"

# The server still works.
[ "$($TMUX list-sessions -F '#{session_windows}')" = 1 ] || fail "list-sessions"

$TMUX kill-server 2>/dev/null
exit 0
