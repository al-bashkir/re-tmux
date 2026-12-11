#!/bin/sh

# A client that sends a command message with fewer arguments than it says gets
# the error "command too long" on its output, and the server goes on.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v socat >/dev/null 2>&1 || { echo "no socat, skipped"; exit 0; }

TMP=$(mktemp)
trap 'rm -f $TMP' 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x20 -y5 cat || exit 1
SOCK=$($TMUX display -p '#{socket_path}')

# One message of the protocol (version 8) in the little endian byte order:
# msg TYPE DATALEN PRINTF-FORMAT-OF-THE-DATA.
byte() { printf '\\%03o' $(($1 & 255)); }
u16() { byte "$1"; byte $(($1 >> 8)); }
u32() { u16 "$1"; u16 $(($1 >> 16)); }
msg() { printf "$(u32 "$1")$(u16 $((16 + $2)))$(u16 0)$(u32 8)$(u32 0)$3"; }

MSG_IDENTIFY_DONE=106 MSG_COMMAND=200 MSG_WRITE_READY=305

# send MESSAGE...: send the messages on one connection, then say that the output
# is ready (the server asks to open stream 2 for the error), wait so that the
# server can answer, and keep what it says in $TMP.
send() {
	( for m in "$@"; do eval "$m"; done; sleep 0.5
	  msg $MSG_WRITE_READY 8 '\002\000\000\000\000\000\000\000'; sleep 1 ) |
		socat -t0 - "UNIX-CONNECT:$SOCK" >$TMP 2>/dev/null
}

# argc 2, but only one string.
send "msg $MSG_IDENTIFY_DONE 0" "msg $MSG_COMMAND 6 '\\002\\000\\000\\000a\\000'"
grep -q 'command too long' $TMP || fail "no error for a missing argument"

# A command that is not found has its own error.
send "msg $MSG_IDENTIFY_DONE 0" "msg $MSG_COMMAND 7 '\\001\\000\\000\\000zz\\000'"
grep -q 'unknown command: zz' $TMP || fail "no error for an unknown command"

# The server still works.
$TMUX has-session 2>/dev/null || fail "the server exited"
[ "$($TMUX list-sessions -F '#{session_windows}')" = 1 ] || fail "list-sessions"

$TMUX kill-server 2>/dev/null
exit 0
