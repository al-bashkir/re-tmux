#!/bin/sh

# A client is found by the name of its tty, with or without "/dev/", and by its
# name. A tty that no client has is not found.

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

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX2 new-session -d -s o -x 80 -y 24 \
	"env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no client attached"
	sleep 0.1
done

$TMUX2 new-window -d -n b "env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-window failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 2 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no second client attached"
	sleep 0.1
done

# Each client is found by its tty, its tty without /dev/ and its name (a
# lookup that failed would give the current client to both).
for tty in $($TMUX list-clients -F '#{client_tty}'); do
	case $tty in
	/dev/?*) ;;
	*) fail "tty '$tty' is not a path in /dev" ;;
	esac
	name=$($TMUX list-clients -F '#{client_name}' -f "#{==:#{client_tty},$tty}")
	for target in "$tty" "${tty#/dev/}" "$name"; do
		want "client $target" "$($TMUX display-message -p -c "$target" '#{client_tty}')" "$tty"
	done
done

# A tty that no client has.
$TMUX lock-client -t /dev/nosuchtty 2>"$OUT/err" &&
	fail "a client was found for a tty that does not exist"
want "error" "$(cat "$OUT/err")" "can't find client: /dev/nosuchtty"

exit 0
