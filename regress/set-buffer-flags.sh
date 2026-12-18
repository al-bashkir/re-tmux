#!/bin/sh

# set-buffer and delete-buffer: a new buffer gets the name bufferN, -b names
# it, -a appends to the buffer that -b names (or makes a new one), -n renames
# the buffer that -b names (or the newest buffer that has no name of its own),
# and a new name that is in use replaces that buffer. Empty names and a
# missing buffer, data or argument give the error of the command.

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# list: the buffers (newest first) with their names and the start of the text.
list() { $TMUX list-buffers -F '#{buffer_name}=#{buffer_sample}' | tr '\n' ' '; }

# set ARGS...: set-buffer (it must work).
set_() { $TMUX set-buffer "$@" || fail "set-buffer $* failed"; }

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# New buffers, -a with and without a name, -b.
set_ a1
want "first" "$(list)" "buffer0=a1 "
set_ -a a2
want "-a, no name" "$(list)" "buffer1=a2 buffer0=a1 "
set_ -a -b nob xyz
want "-a, new name" "$(list)" "nob=xyz buffer1=a2 buffer0=a1 "
set_ -b named n1
want "-b" "$(list)" "named=n1 nob=xyz buffer1=a2 buffer0=a1 "
set_ -a -b named n2
want "-a -b" "$(list)" "named=n1n2 nob=xyz buffer1=a2 buffer0=a1 "

# -n renames the newest buffer that has no name of its own, or the one that -b
# names (once only: the old name is gone).
set_ -n renamed
want "-n" "$(list)" "named=n1n2 nob=xyz renamed=a2 buffer0=a1 "
set_ -b named -n n3
want "-b -n" "$(list)" "n3=n1n2 nob=xyz renamed=a2 buffer0=a1 "
want "old name" "$(err set-buffer -b named -n n3)" "unknown buffer: named"

# A new name that is in use replaces that buffer.
set_ -b n3 -n buffer0
want "replace" "$(list)" "buffer0=n1n2 nob=xyz renamed=a2 "
want "gone" "$(err set-buffer -b n3 -n renamed)" "unknown buffer: n3"
want "no such buffer" "$(err set-buffer -b nosuch -n x)" "unknown buffer: nosuch"
want "no buffer for -n" "$(err set-buffer -n x)" "no buffer"
want "empty new name" "$(err set-buffer -b renamed -n '')" "new name is empty"
want "list is the same" "$(list)" "buffer0=n1n2 nob=xyz renamed=a2 "

# -b with new text replaces it (the buffer comes to the top); the names can
# have a space and a colon.
set_ -b renamed 'new text'
want "-b text" "$(list)" "renamed=new text buffer0=n1n2 nob=xyz "
set_ -b 'a b' sp
set_ -b 'a:b' colon
want "names" "$(list)" "a:b=colon a b=sp renamed=new text buffer0=n1n2 nob=xyz "
want "empty name" "$(err set-buffer -b '' e)" "empty buffer name"

# Empty text does nothing; no text is an error.
set_ ''
set_ -a ''
set_ -b renamed -a ''
want "empty text" "$(list)" "a:b=colon a b=sp renamed=new text buffer0=n1n2 nob=xyz "
want "no data" "$(err set-buffer)" "no data specified"
want "arguments" "$(err set-buffer a b)" "command set-buffer: too many arguments (need at most 1)"
want "flag" "$(err set-buffer -x)" "command set-buffer: unknown flag -x"
want "-n value" "$(err set-buffer -n)" "command set-buffer: -n expects an argument"

# Text with a line feed and a tab, and -a keeps the bytes.
set_ -b multi 'line1
line2'
set_ -a -b multi '
line3'
want "lines" "$($TMUX show-buffer -b multi)" "line1
line2
line3"
want "sample" "$(list | cut -d ' ' -f 1)" "multi=line1\\nline2\\nline3"
set_ -b tab "$(printf 'a\tb')"
want "tab size" "$($TMUX list-buffers -F '#{buffer_size}' -f '#{==:#{buffer_name},tab}')" 3
want "tab" "$($TMUX show-buffer -b tab | od -An -c | tr -d ' ')" 'a\tb'

# delete-buffer: by name, or the newest buffer that has no name of its own.
want "delete no such" "$(err delete-buffer -b nosuch)" "unknown buffer: nosuch"
$TMUX delete-buffer -b renamed || fail "delete-buffer -b failed"
$TMUX delete-buffer -b multi || fail "delete-buffer multi failed"
$TMUX delete-buffer -b tab || fail "delete-buffer tab failed"
want "deleted" "$(list)" "a:b=colon a b=sp buffer0=n1n2 nob=xyz "
want "delete no top" "$(err delete-buffer)" "no buffer"
$TMUX delete-buffer -b buffer0 || fail "delete-buffer buffer0 failed"
want "deleted 2" "$(list)" "a:b=colon a b=sp nob=xyz "

exit 0
