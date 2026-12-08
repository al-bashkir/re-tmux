#!/bin/sh

# The config file of -f keeps its bytes. A file with a name that is not valid
# UTF-8 is loaded, and the error of a file that is not there shows the name with
# its bytes as they are. The control client gets the errors as %config-error
# lines, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest"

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

# stop: stop the server and wait until it has exited.
stop() { stop_server $TMUX || fail "the server does not stop"; }

# errors FILE: the %config-error lines that a control client gets when the
# server starts with the config file FILE.
errors()
{
	(sleep 1) | $TMUX -f "$1" -C new-session -s s 2>&1 | grep -a '^%config-error'
	stop
}

# want WHAT TEXT GOT: TEXT, with the bytes as they are, must be GOT.
want()
{
	text=$(printf '%s\n' "$2" | od -An -c)
	got=$(printf '%s\n' "$3" | od -An -c)
	[ "$text" = "$got" ] || fail "$1: got '$got', want '$text'"
}

cd "$OUT" || fail "cd failed"

for byte in '\200' '\351'; do
	bad=$(printf "c${byte}d")

	# The file is loaded.
	echo 'set -g @loaded yes' >"$OUT/ok$bad.conf"
	got=$($TMUX -f "$OUT/ok$bad.conf" new-session -d -s s \; show-options -gqv @loaded)
	want "loaded with $byte" yes "$got"
	stop

	# A file that is not there.
	want "missing with $byte" \
		"%config-error /nonexistent/m$bad.conf: No such file or directory" \
		"$(errors "/nonexistent/m$bad.conf")"
done

exit 0
