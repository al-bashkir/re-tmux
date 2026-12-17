#!/bin/sh

# #{client_key_table} has the bytes of the name of the key table as they are,
# also when they are not valid UTF-8 (the bytes \200 and \351), as tmux 3.8
# does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
# -u: the client takes UTF-8 whatever the environment says.
TMUX="$TEST_TMUX -u -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# check NAME BYTES: the client uses a key table with these bytes as its name.
check()
{
	$TMUX bind -T "$2" a display-message x || fail "$1: bind-key failed"
	$TMUX switch-client -c "$C" -T "$2" || fail "$1: switch-client failed"
	got=$($TMUX display-message -p -c "$C" '[#{client_key_table}]' | od -An -v -tx1 | tr -d ' \n')
	want=$(printf '[%s]\n' "$2" | od -An -v -tx1 | tr -d ' \n')
	[ "$got" = "$want" ] || fail "$1: got '$got', want '$want'"
	$TMUX switch-client -c "$C" -T root || fail "$1: switch-client to root failed"
}

check "ascii" "$(printf 'xy')"
check "200" "$(printf 'x\200y')"
check "351" "$(printf 'x\351y')"

$TMUX2 kill-server 2>/dev/null
stop_server $TMUX || fail "the server does not stop"
exit 0
