#!/bin/sh

# bind-key keeps the bytes of its command, also when they are not valid UTF-8
# (here 0x80 and 0xe9): a command that is one string is stored with its bytes,
# and the error of the parser (an unknown command name) shows them, for the
# string and for the arguments. This is as in tmux 3.8.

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

	# The parser error shows the name of the command.
	want "unknown command $b" "$(err bind-key -T t a "nosuch$bad")" \
		"$(bytes "unknown command: nosuch$bad")"
	want "unknown command, arguments $b" "$(err bind-key -T t a "nosuch$bad" x)" \
		"$(bytes "unknown command: nosuch$bad")"

	# A command that is one string keeps its bytes.
	$TMUX bind-key -T t a "display-message -p 'c$bad'" || fail "bind $b"
	$TMUX bind-key -T t b display-message -p "c$bad" || fail "bind arguments $b"
	# (list-keys shows a byte that is not valid UTF-8 as its octal escape.)
	got=$($TMUX list-keys -T t)
	want "string $b" "$got" "bind-key  -T t a display-message -p cx${b}y
bind-key  -T t b display-message -p cx${b}y"
	$TMUX unbind-key -a -T t || fail "unbind $b"
done

exit 0
