#!/bin/sh

# The configuration files of the server (-f): more than one -f loads the files
# in the order of the arguments, and the command of the first client runs after
# all of them. A file can source another file. A file with a syntax error runs
# no command, but the server starts, and the error has the path as it was
# given. A control client gets the error as a %config-error line.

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

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# stop: stop the server and wait until it has exited.
stop() { stop_server $TMUX || fail "the server does not stop"; }

cd "$OUT" || fail "cd failed"
echo 'set -g @o 1' >a.conf
echo 'set -ag @o 2' >b.conf
printf 'set -g @e 1\nbogus\n' >bad.conf
printf 'source-file %s/a.conf\nset -ag @o x\n' "$OUT" >c.conf

# The files run in the order of the arguments, before the command of the client.
want "two files" "$($TMUX -f a.conf -f b.conf new-session -d -s s \; show-options -gv @o)" "12"
stop
want "reverse" "$($TMUX -f b.conf -f a.conf new-session -d -s s \; show-options -gqv @o)" "1"
stop

# A file that sources a file, and the commands after the source-file command.
want "source-file" "$($TMUX -f c.conf new-session -d -s s \; show-options -gv @o)" "1x"
stop

# A syntax error: no command of the file runs, and the server starts.
want "syntax error" "$($TMUX -f bad.conf new-session -d -s s \; show-options -gqv @e)" ""
want "server runs" "$($TMUX list-sessions -F '#{session_name}')" "s"
stop

# A control client gets the error with the path as it was given.
out=$( (sleep 1) | $TMUX -f bad.conf -C new-session -s s 2>&1 | grep '^%config-error')
want "control" "$out" "%config-error bad.conf:2: unknown command: bogus"

exit 0
