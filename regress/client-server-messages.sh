#!/bin/sh

# What a client does with the messages of a server. A socat process plays the server: it sends
# the messages of a file as soon as the client connects. A client that has no session yet gets
# MSG_EXIT, MSG_SHUTDOWN, MSG_EXITED, MSG_VERSION, MSG_OLDSTDIN, MSG_SHELL and an unknown type; a
# client that got MSG_READY gets MSG_DETACH, MSG_EXIT, MSG_SHUTDOWN, MSG_EXEC, MSG_LOCK and an
# unknown type. The exit status, the output and the effect (a file written) are checked, with bytes
# that are not valid UTF-8 (0xe9) in the texts of the server.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

command -v socat >/dev/null 2>&1 || { echo "no socat, skipped"; exit 0; }

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
N=0
SOCAT=

cleanup()
{
	[ -n "$SOCAT" ] && kill "$SOCAT" 2>/dev/null
	cd /
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# Build the messages of the protocol (version 8) in the little endian byte order.
byte() { printf '\\%03o' $(($1 & 255)); }
u16() { byte "$1"; byte $(($1 >> 8)); }
u32() { u16 "$1"; u16 $(($1 >> 16)); }

# msg TYPE [FILE]: one message to the file "reply", with the data of the file, if there is one.
msg()
{
	size=0
	[ -z "$2" ] || size=$(wc -c <"$2")
	printf "$(u32 "$1")$(u16 $((16 + size)))$(u16 0)$(u32 8)$(u32 0)" >>"$DIR/reply"
	[ -z "$2" ] || cat "$2" >>"$DIR/reply"
}

# text TEXT...: the data with each text and a NUL byte after it.
text() { for t in "$@"; do printf '%s\0' "$t"; done >"$DIR/data"; }

# exitdata VALUE TEXT: the data of MSG_EXIT: the value (an int), then the text and a NUL byte.
exitdata() { { printf "$(u32 "$1")"; printf '%s\0' "$2"; } >"$DIR/data"; }

MSG_VERSION=12
MSG_DETACH=201 MSG_EXIT=203 MSG_EXITED=204 MSG_LOCK=206 MSG_READY=207 MSG_SHELL=209
MSG_SHUTDOWN=210 MSG_OLDSTDIN=212 MSG_EXEC=217

E=$(printf '\351')

# run NAME ARGS...: start a server that sends the file "reply", run the client with the arguments,
# and set RC, OUT and ERR to its status and the files of its output.
run()
{
	name=$1
	shift
	N=$((N + 1))
	sock=$DIR/s$N
	socat "UNIX-LISTEN:$sock,fork" "SYSTEM:cat $DIR/reply; sleep 2" >/dev/null 2>&1 &
	SOCAT=$!
	# The server is ready when a connection is accepted (the first one is for this check).
	n=0
	until socat -u /dev/null "UNIX-CONNECT:$sock" 2>/dev/null; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$name: no socket"
		sleep 0.1
	done
	timeout 20 $TEST_TMUX -f/dev/null -S "$sock" "$@" </dev/null >"$DIR/out" 2>"$DIR/err"
	RC=$?
	kill "$SOCAT" 2>/dev/null
	wait "$SOCAT" 2>/dev/null
	SOCAT=
	rm -f "$DIR/reply"
}

# want NAME RC OUT ERR: the status and the bytes of the output of the last run.
want()
{
	[ "$RC" -eq "$2" ] || fail "$1: the status is $RC, not $2"
	printf '%s' "$3" >"$DIR/want"
	cmp -s "$DIR/want" "$DIR/out" || fail "$1: the output is '$(cat -v "$DIR/out")'"
	printf '%s' "$4" >"$DIR/want"
	cmp -s "$DIR/want" "$DIR/err" || fail "$1: the error is '$(cat -v "$DIR/err")'"
}

NL='
'

# A client with no session.
msg $MSG_VERSION
run version list-sessions
want version 1 "" "protocol version mismatch (client 8, server 8)$NL"

msg $MSG_OLDSTDIN
run oldstdin list-sessions
want oldstdin 0 "" "server version is too old for client$NL"

exitdata 3 "bye$E"
msg $MSG_EXIT "$DIR/data"
run exit list-sessions
want exit 3 "" "bye$E$NL"

printf "$(u32 5)" >"$DIR/data"
msg $MSG_EXIT "$DIR/data"
run "exit with a value" list-sessions
want "exit with a value" 5 "" ""

msg $MSG_EXIT
run "exit with no data" list-sessions
want "exit with no data" 0 "" ""

exitdata 0 "down$E"
msg $MSG_SHUTDOWN "$DIR/data"
run shutdown list-sessions
want shutdown 0 "" "down$E$NL"

msg $MSG_EXITED
run exited list-sessions
want exited 0 "" ""

msg 399
msg $MSG_EXITED
run "unknown type" list-sessions
want "unknown type" 0 "" ""

text "/bin/sh"
msg $MSG_SHELL "$DIR/data"
run shell -c "echo \"\$0 \$SHELL\" >$DIR/shell"
want shell 0 "" ""
[ "$(cat "$DIR/shell")" = "sh /bin/sh" ] || fail "shell: got '$(cat "$DIR/shell" 2>&1)'"

# A client with a session.
msg $MSG_READY
text "sess$E"
msg $MSG_DETACH "$DIR/data"
msg $MSG_EXITED
run detach list-sessions
want detach 0 "[detached (from session sess$E)]$NL" ""

msg $MSG_READY
exitdata 2 "gone$E"
msg $MSG_EXIT "$DIR/data"
msg $MSG_EXITED
run "attached exit" list-sessions
want "attached exit" 2 "[gone$E]$NL" ""

msg $MSG_READY
msg $MSG_EXIT
msg $MSG_EXITED
run "attached exit with no data" list-sessions
want "attached exit with no data" 0 "[exited]$NL" ""

msg $MSG_READY
msg $MSG_SHUTDOWN
msg $MSG_EXITED
run "attached shutdown" list-sessions
want "attached shutdown" 1 "[server exited]$NL" ""

msg $MSG_READY
text "echo \"\$0 \$SHELL\" >$DIR/exec" "/bin/sh"
msg $MSG_EXEC "$DIR/data"
msg $MSG_EXITED
run exec list-sessions
want exec 0 "" ""
[ "$(cat "$DIR/exec")" = "sh /bin/sh" ] || fail "exec: got '$(cat "$DIR/exec" 2>&1)'"

msg $MSG_READY
text "echo locked >$DIR/lock"
msg $MSG_LOCK "$DIR/data"
msg $MSG_EXITED
run lock list-sessions
want lock 0 "" ""
[ "$(cat "$DIR/lock")" = locked ] || fail "lock: got '$(cat "$DIR/lock" 2>&1)'"

msg $MSG_READY
msg $MSG_VERSION
msg $MSG_EXITED
run "attached unknown type" list-sessions
want "attached unknown type" 0 "" ""
exit 0
