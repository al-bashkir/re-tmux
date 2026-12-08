#!/bin/sh

# unbind-key keeps the bytes of the key and of the table in its errors, also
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

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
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

for b in '\200' '\351'; do
	bad=$(printf "x${b}y")

	want "key $b" "$(err unbind-key "$bad")" \
		"$(bytes "unknown key: $bad")"
	want "-T key $b" "$(err unbind-key -T t "$bad")" \
		"$(bytes "unknown key: $bad")"
	want "table $b" "$(err unbind-key -T "$bad" a)" \
		"$(bytes "table $bad doesn't exist")"
	want "-a table $b" "$(err unbind-key -a -T "$bad")" \
		"$(bytes "table $bad doesn't exist")"
done

exit 0
