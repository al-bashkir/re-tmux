#!/bin/sh

# command-prompt keeps the bytes of the type in the error "unknown type", also
# when they are not valid UTF-8 (here 0x80 and 0xe9). This is as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# err ARGS...: the error text of a command that must fail, as the output of od -c.
err()
{
	out=$($TMUX "$@" 2>&1 | od -An -c | tr -s ' ' | tr -d '\n') && :
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# The text of an error as the output of od -c for the string WANT.
bytes() { printf '%s\n' "$1" | od -An -c | tr -s ' ' | tr -d '\n'; }

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
# The command needs a target client: one runs in an outer server.
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

for b in '\200' '\351'; do
	bad=$(printf "x${b}y")

	want "type $b" "$(err command-prompt -t "$C" -T "$bad")" \
		"$(bytes "unknown type: $bad")"
done

exit 0
