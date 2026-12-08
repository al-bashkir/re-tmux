#!/bin/sh

# A command line of a control client keeps its bytes that are not valid UTF-8:
# the errors of kill-session, rename-session, attach-session and detach-client
# name the target with its own bytes, a session name that is not valid UTF-8 is
# refused (it is not changed to U+FFFD), and the text of a parse error keeps the
# bytes of the command.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
IN=$DIR/in
OUT=$DIR/out
PID=

cleanup()
{
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s t -x 40 -y 10 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s u -x 40 -y 10 sleep 100 || fail "new-session failed"

mkfifo "$IN"
: >"$OUT"
$TMUX -C attach-session -t t <"$IN" >"$OUT" 2>&1 &
PID=$!
exec 3>"$IN"

# wait_for TEXT: wait (at most 5 s) until the output has the line TEXT. The
# bytes are compared as bytes.
wait_for()
{
	n=0
	until LC_ALL=C grep -qxF -- "$1" "$OUT"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "missing: $1: $(cat -v "$OUT")"
		sleep 0.1
	done
}

# check ERROR COMMAND...: send the command and wait for the line ERROR.
check()
{
	want=$1
	shift
	printf '%s\n' "$*" >&3
	wait_for "$want"
}

for byte in '\200' '\351'; do
	bad=$(printf "x${byte}y")
	check "can't find session: $bad" "kill-session -t \"$bad\""
	check "can't find session: $bad" "rename-session -t \"$bad\" new"
	check "invalid session name: $bad" "rename-session -t u \"$bad\""
	check "can't find session: $bad" "attach-session -t \"$bad\""
	check "can't find client: $bad" "detach-client -t \"$bad\""
	check "$bad" "display-message -p \"$bad\""
	check "parse error: unknown command: $bad" "$bad"
done

# The session has its name still.
[ "$($TMUX list-sessions -F '#{session_name}' | tr '\n' ' ')" = "t u " ] ||
	fail "session names changed: $($TMUX list-sessions -F '#{session_name}')"

exit 0
