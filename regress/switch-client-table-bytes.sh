#!/bin/sh

# switch-client -T with the name of a key table that does not exist and that is
# not valid UTF-8: the error text has the bytes of the name as they are.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
# -u: the client takes UTF-8 whatever the environment says (a client that does
# not has the bytes that are not valid UTF-8 of its messages changed to _).
TMUX="$TEST_TMUX -u -Ltest -f/dev/null"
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

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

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

name=$(printf 'a\351b')
want "table" "$($TMUX switch-client -c "$C" -T "$name" 2>&1)" "$(printf 'table a\351b doesn'"'"'t exist')"
name=$(printf '\200')
want "table 200" "$($TMUX switch-client -c "$C" -T "$name" 2>&1)" "$(printf 'table \200 doesn'"'"'t exist')"
want "table ascii" "$($TMUX switch-client -c "$C" -T nosuch 2>&1)" "table nosuch doesn't exist"

# The client keeps its key table.
want "key table" "$($TMUX list-clients -F '#{client_key_table}')" "root"

exit 0
