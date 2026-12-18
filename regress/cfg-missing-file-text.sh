#!/bin/sh

# The text of a config file that cannot be opened is the text of strerror, with
# no number after it ("No such file or directory"), as tmux 3.8 prints it. The
# control client gets the error as a %config-error line.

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

# A file that is not there.
want "missing" \
	"%config-error /nonexistent/missing.conf: No such file or directory" \
	"$(errors /nonexistent/missing.conf)"

exit 0
