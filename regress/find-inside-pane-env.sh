#!/bin/sh

# A client that has no session is in the pane that TMUX_PANE names, if the
# variable is "%" and the number of a pane. For any other value (no "%", extra
# text, a pane that does not exist) the client is in no pane, and it uses the
# most recently active session.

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
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

unset TMUX_PANE
$TMUX new-session -d -s first -x 80 -y 24 sleep 100 || fail "new-session first failed"
sleep 1
$TMUX new-session -d -s second -x 80 -y 24 sleep 100 || fail "new-session second failed"

# session WHAT VALUE: the session of a client with TMUX_PANE=VALUE.
session()
{
	TMUX_PANE=$2 $TMUX display-message -p '#{session_name} #{pane_id}'
}

want "no variable" "$($TMUX display-message -p '#{session_name} #{pane_id}')" "second %1"
want "first pane" "$(session "first pane" '%0')" "first %0"
want "second pane" "$(session "second pane" '%1')" "second %1"
want "no such pane" "$(session "no such pane" '%9')" "second %1"
want "no percent" "$(session "no percent" '0')" "second %1"
want "extra text" "$(session "extra text" '%0x')" "second %1"
want "empty" "$(session "empty" '')" "second %1"
want "only percent" "$(session "only percent" '%')" "second %1"

exit 0
