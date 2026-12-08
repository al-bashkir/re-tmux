#!/bin/sh

# save-buffer, show-buffer and load-buffer: the path is a format (a relative
# path is relative to the working directory of the client), -b names a buffer
# or the newest automatic buffer is used, -a appends, "-" is the standard
# input or output of the client, and a control client gets the text of
# show-buffer as output. The errors have the reason, then the full path.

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

# The working directory of the client, as the server sees it.
mkdir "$OUT/work" || fail "mkdir failed"
cd "$OUT/work" || fail "cd failed"
D=$(pwd -P)

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# No buffer at all, and a buffer that does not exist.
want "show-buffer, none" "$(err show-buffer)" "no buffers"
want "save-buffer, none" "$(err save-buffer x.out)" "no buffers"
want "show-buffer -b" "$(err show-buffer -b nosuch)" "no buffer nosuch"
want "save-buffer -b" "$(err save-buffer -b nosuch x.out)" "no buffer nosuch"

# The path of save-buffer is a format, and a relative path is in the working
# directory of the client. -a appends.
$TMUX set-buffer -b one hello || fail "set-buffer failed"
$TMUX save-buffer -b one '#{session_name}.out' || fail "save-buffer format failed"
want "format path" "$(cat s.out)" "hello"
$TMUX save-buffer -b one rel.out || fail "save-buffer rel failed"
$TMUX save-buffer -a -b one rel.out || fail "save-buffer -a failed"
want "append" "$(cat rel.out)" "hellohello"
$TMUX save-buffer -b one "$D/abs.out" || fail "save-buffer abs failed"
want "absolute path" "$(cat "$D/abs.out")" "hello"

# Without -b the newest automatic buffer is used (a named buffer is not one).
$TMUX set-buffer auto1 || fail "set-buffer failed"
$TMUX save-buffer top.out || fail "save-buffer top failed"
want "newest" "$(cat top.out)" "auto1"
want "show-buffer newest" "$($TMUX show-buffer)" "auto1"

# The errors of save-buffer.
mkdir dir || fail "mkdir failed"
want "directory" "$(err save-buffer -b one dir)" "Is a directory: $D/dir"
want "no such directory" "$(err save-buffer -b one /nonexistent-dir/x)" "No such file or directory: /nonexistent-dir/x"

# load-buffer: the path is a format, -b names the buffer, the error has the
# full path, and a file with no bytes makes no buffer.
printf 'LOAD' >s.in
$TMUX load-buffer -b ld '#{session_name}.in' || fail "load-buffer format failed"
want "load -b" "$($TMUX show-buffer -b ld)" "LOAD"
$TMUX load-buffer s.in || fail "load-buffer failed"
want "load auto" "$($TMUX show-buffer)" "LOAD"
before=$($TMUX list-buffers -F '#{buffer_name}' | tr '\n' ' ')
: >empty.in
$TMUX load-buffer -b emp empty.in || fail "load-buffer empty failed"
want "empty file" "$($TMUX list-buffers -F '#{buffer_name}' | tr '\n' ' ')" "$before"
want "missing" "$(err load-buffer nosuch.in)" "No such file or directory: $D/nosuch.in"
want "directory" "$(err load-buffer dir)" "Input/output error: $D/dir"
want "empty name" "$(err load-buffer -b '' s.in)" "empty buffer name"

# The standard input and output of the client.
printf 'IN' | $TMUX load-buffer -b stdin - || fail "load-buffer - failed"
want "stdin" "$($TMUX show-buffer -b stdin)" "IN"
want "save-buffer -" "$($TMUX save-buffer -b stdin -)" "IN"

# A control client: show-buffer is output, and "-" has no descriptor.
want "control show-buffer" \
	"$(printf 'show-buffer -b one\n' | $TMUX -C attach 2>&1 | grep -v '^%')" "hello"
want "control save-buffer -" \
	"$(printf 'save-buffer -b one -\n' | $TMUX -C attach 2>&1 | grep -v '^%')" \
	"Bad file descriptor: -"
want "control load-buffer -" \
	"$(printf 'load-buffer -b cl -\n' | $TMUX -C attach 2>&1 | grep -v '^%')" \
	"Bad file descriptor: -"

# -w asks the terminal of the target client to set its clipboard, and does
# nothing when there is no such client.
$TMUX load-buffer -w -b w s.in || fail "load-buffer -w failed"
want "load -w" "$($TMUX show-buffer -b w)" "LOAD"

exit 0
