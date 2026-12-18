#!/bin/sh

# The name of an automatic buffer is the prefix (the argument of copy-line and
# the other copy commands) and a number. The prefix is bytes, and tmux 3.8 keeps
# them in the name: list-buffers, the -b of the buffer commands, the order of
# the names and the messages of a control client have them as they are. The
# bytes of a name are not changed to text such as %s-invalid-utf8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
IN=$DIR/in
OUT=$DIR/out
PID=

cleanup()
{
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	stop_server $TMUX
	rm -f "$IN" "$OUT" "$DIR/saved" "$DIR/tmux-$(id -u)/test"
	rmdir "$DIR/tmux-$(id -u)" "$DIR"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# bytes TEXT: the bytes of the text as a list that a variable can keep.
bytes() { printf '%s' "$1" | od -An -c; }

# same WHAT GOT WANT: compare as bytes.
same()
{
	[ "$(bytes "$2")" = "$(bytes "$3")" ] || fail "$1: got '$(bytes "$2")', want '$(bytes "$3")'"
}

# copy PREFIX: copy the line of the pane with the prefix of the name.
copy()
{
	$TMUX copy-mode || fail "copy-mode"
	$TMUX send-keys -X top-line || fail "top-line"
	$TMUX send-keys -X copy-line "$1" || fail "copy-line"
}

# The pane prints a byte that is alone (80): in the grid it is U+FFFD.
$TMUX new -d -x40 -y5 "printf 'P\\200y line\\n'; cat" || fail "new"
n=0
while ! $TMUX capture-pane -p | grep -q line; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no output of the pane"
	sleep 0.1
done
data=$(printf 'P\357\277\275y line')

# The control client sees the events of the buffers.
mkfifo "$IN"
: >"$OUT"
$TMUX -C attach-session <"$IN" >"$OUT" 2>&1 &
PID=$!
exec 3>"$IN"

# wait_for TEXT: wait (at most 5 s) until the output has the line TEXT.
wait_for()
{
	n=0
	until LC_ALL=C grep -qxF -- "$1" "$OUT"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "missing: $1: $(cat -v "$OUT")"
		sleep 0.1
	done
}

a=$(printf 'P\200y')
b=$(printf 'P\351y')
c=$(printf 'P\364\220\200\200')
copy "$a"
copy "$b"
copy "$c"
copy Pa
wait_for "%paste-buffer-changed $a"0
wait_for "%paste-buffer-changed Pa"3

# The names, the newest first and in the order of the names.
want=$(printf '%s\n' "Pa3" "$c"2 "$b"1 "$a"0)
same "list-buffers" "$($TMUX list-buffers -F '#{buffer_name}')" "$want"
want=$(printf '%s\n' "Pa3" "$a"0 "$b"1 "$c"2)
same "list-buffers -O name" "$($TMUX list-buffers -O name -F '#{buffer_name}')" "$want"
want=$(printf '%s\n' "$c"2 "$b"1 "$a"0 "Pa3")
same "list-buffers -O name -r" "$($TMUX list-buffers -O name -r -F '#{buffer_name}')" "$want"
same "buffer_size" "$($TMUX list-buffers -F '#{buffer_name}:#{buffer_size}' | head -1)" "Pa3:10"

# The commands find the buffer by the bytes of its name.
same "show-buffer" "$($TMUX show-buffer -b "$a"0)" "$data"
$TMUX save-buffer -b "$b"1 "$DIR/saved" || fail "save-buffer"
same "save-buffer" "$(cat "$DIR/saved")" "$data"
$TMUX paste-buffer -b "$a"0 || fail "paste-buffer"
n=0
while [ "$($TMUX capture-pane -p | grep -c "$data")" != 2 ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "paste-buffer: the pane has no pasted data"
	sleep 0.1
done

# A buffer with these bytes in its name takes no data: the name of a buffer
# that set-buffer makes is text.
err=$($TMUX set-buffer -a -b "$a"0 more 2>&1) && fail "set-buffer -a: no error"
same "set-buffer -a" "$err" "invalid buffer name: $a"0
same "show-buffer after set-buffer -a" "$($TMUX show-buffer -b "$a"0)" "$data"

# A buffer is renamed and deleted by its name, and the events have the name.
$TMUX set-buffer -b "$a"0 -n renamed || fail "set-buffer -n"
want=$(printf '%s\n' "Pa3" "$c"2 "$b"1 renamed)
same "list-buffers after rename" "$($TMUX list-buffers -F '#{buffer_name}')" "$want"
wait_for "%paste-buffer-deleted $a"0
wait_for "%paste-buffer-changed renamed"
$TMUX delete-buffer -b "$c"2 || fail "delete-buffer"
wait_for "%paste-buffer-deleted $c"2
want=$(printf '%s\n' "Pa3" "$b"1 renamed)
same "list-buffers after delete" "$($TMUX list-buffers -F '#{buffer_name}')" "$want"

# The oldest automatic buffers go when there are too many: the names that
# stay have their bytes.
$TMUX set -g buffer-limit 2 || fail "set buffer-limit"
copy "$a"
want=$(printf '%s\n' "$a"4 "Pa3" renamed)
same "list-buffers with a limit" "$($TMUX list-buffers -F '#{buffer_name}')" "$want"
wait_for "%paste-buffer-deleted $b"1

# append-selection sets the newest automatic buffer again by its name. The
# name has bytes that set-buffer refuses, so the buffers stay as they are.
$TMUX copy-mode || fail "copy-mode"
$TMUX send-keys -X top-line || fail "top-line"
$TMUX send-keys -X select-line || fail "select-line"
$TMUX send-keys -X append-selection || fail "append-selection"
same "list-buffers after append-selection" "$($TMUX list-buffers -F '#{buffer_name}:#{buffer_size}')" "$(printf '%s\n' "$a"4:10 Pa3:10 renamed:10)"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
exit 0
