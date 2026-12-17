#!/bin/sh

# The files of the client: load-buffer - reads the standard input of the
# client, save-buffer - and show-buffer write to its standard output, with data
# that is larger than a pipe; save-buffer -a appends to a file. A client that
# goes away while it reads or writes does not stop the server, and a read that
# does not finish leaves no buffer.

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

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# About 2 MB, far more than a pipe holds.
seq 1 300000 >"$OUT/data" || fail "seq failed"
size=$(wc -c <"$OUT/data")
sum=$(cksum <"$OUT/data")

# load-buffer - from the standard input of the client.
$TMUX load-buffer -b big - <"$OUT/data" || fail "load-buffer - failed"
want "size" "$($TMUX list-buffers -F '#{buffer_name}:#{buffer_size}')" "big:$size"

# save-buffer - and show-buffer to the standard output.
want "save-buffer -" "$($TMUX save-buffer -b big - | cksum)" "$sum"
want "show-buffer" "$($TMUX show-buffer -b big | cksum)" "$sum"

# A file: save-buffer writes it, -a appends to it.
$TMUX save-buffer -b big "$OUT/file" || fail "save-buffer failed"
want "file" "$(cksum <"$OUT/file")" "$sum"
$TMUX save-buffer -a -b big "$OUT/file" || fail "save-buffer -a failed"
want "file -a" "$(wc -c <"$OUT/file")" "$((size * 2))"

# The reader of the output goes away: the client ends, the server stays.
want "head" "$($TMUX save-buffer -b big - 2>/dev/null | head -c 10 | tr '\n' ' ')" "1 2 3 4 5 "
$TMUX has-session -t s || fail "the server does not work after a broken pipe"
want "buffer after the pipe" "$($TMUX list-buffers -F '#{buffer_size}')" "$size"
$TMUX show-buffer -b big 2>/dev/null | head -c 10 >/dev/null
$TMUX has-session -t s || fail "the server does not work after show-buffer and a broken pipe"

# The client goes away while it reads: the server stays, and there is no buffer.
(
	printf 'part'
	sleep 5
) 2>/dev/null | $TMUX load-buffer -b partial - 2>/dev/null &
pid=$!
$TMUX has-session -t s || fail "has-session failed"
kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
$TMUX has-session -t s || fail "the server does not work after a client was killed in a read"
want "partial" "$($TMUX list-buffers -F '#{buffer_name}' | tr '\n' ' ')" "big "

# The client goes away while the server writes to it.
$TMUX save-buffer -b big - 2>/dev/null | (sleep 1; head -c 1 >/dev/null) &
pid=$!
$TMUX has-session -t s || fail "has-session failed"
wait "$pid" 2>/dev/null
$TMUX has-session -t s || fail "the server does not work after a client that stopped reading"

# Errors.
want "no buffer" "$(err save-buffer -b nosuch -)" "no buffer nosuch"
want "show no buffer" "$(err show-buffer -b nosuch)" "no buffer nosuch"
want "no file" "$(err load-buffer -b x "$OUT/nosuch")" "No such file or directory: $OUT/nosuch"
want "arguments" "$(err load-buffer a b)" "command load-buffer: too many arguments (need at most 1)"

exit 0
