#!/bin/sh

# set-buffer -w and load-buffer -w also ask the terminal of the client to set
# its selection: the terminal gets OSC 52 with the data in base64 and an empty
# clipboard name. Without -w, the terminal gets nothing. The server runs with
# -vv, so the file tmux-out-PID.log has a copy of the output that it sends to
# its clients.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# The log is read as text with grep -a. osc BASE64: does the log have OSC 52
# with an empty clipboard name and this data, ended with BEL?
osc()
{
	cat tmux-out-*.log 2>/dev/null | grep -aqF "$(printf '\033]52;;%s\007' "$1")"
}
# wait_osc BASE64: wait (at most 5 s) until the log has it.
wait_osc()
{
	n=0
	until osc "$1"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "no OSC 52 with $1 in the log"
		sleep 0.1
	done
}

cd "$OUT" || exit 1

$TMUX -vv new -d -s s1 -x40 -y10 'sleep 100' || fail "new-session failed"
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest attach" ||
	fail "outer new-session failed"
n=0
until [ -n "$($TMUX list-clients -F x)" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no client"
	sleep 0.1
done

# Without -w the terminal gets nothing. The next command with -w makes the
# data of this one show if it was sent (cGxhaW4= is plain).
$TMUX set-buffer plain || fail "set-buffer failed"
# -w: the data of the buffer, in base64 (c2V0YnVm is setbuf).
$TMUX set-buffer -w setbuf || fail "set-buffer -w failed"
wait_osc c2V0YnVm
osc cGxhaW4= && fail "OSC 52 for set-buffer without -w"
# -a -w: the data of the whole buffer (aGVsbG9tb3Jl is hellomore).
$TMUX set-buffer -b named hello || fail "set-buffer -b failed"
$TMUX set-buffer -a -w -b named more || fail "set-buffer -a -w failed"
wait_osc aGVsbG9tb3Jl

# load-buffer -w (bG9hZGVk is loaded).
printf loaded >"$OUT/data"
$TMUX load-buffer -w "$OUT/data" || fail "load-buffer -w failed"
wait_osc bG9hZGVk

exit 0
