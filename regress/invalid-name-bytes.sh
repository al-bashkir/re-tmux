#!/bin/sh

# A session, window or buffer name that is not valid UTF-8 is refused, and the
# error shows the name with its bytes as they are, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -f "$TMP"; exit 1; }
# refused WHAT COMMAND...: the command must fail with the exact error.
refused() {
	what=$1; shift
	want=$(printf 'invalid %s name: a\377b\n' "$what" | od -An -c)
	out=$("$@" 2>&1 | od -An -c)
	[ "$out" = "$want" ] || fail "$*: got '$out', want '$want'"
}

bad=$(printf 'a\377b')

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX splitw -d 'sleep 100' || exit 1

refused window $TMUX break-pane -d -n "$bad" -s :.1
refused window $TMUX new-window -d -n "$bad"
refused window $TMUX rename-window "$bad"
refused window $TMUX new-session -d -n "$bad" -s other
refused session $TMUX new-session -d -s "$bad"
refused session $TMUX rename-session "$bad"
refused "session group" $TMUX new-session -d -t "$bad"

[ "$($TMUX list-windows | wc -l)" = 1 ] || fail "a window was made"
[ "$($TMUX list-sessions | wc -l)" = 1 ] || fail "a session was made"
# The names that were refused did not change the old ones.
[ "$($TMUX display -p '#{window_name}')" != "$bad" ] || fail "window renamed"

# A buffer name is checked when a buffer is made or renamed. load-buffer
# needs data: tmux checks no name for an empty buffer.
printf data > "$TMP"
$TMUX set-buffer -b good data || exit 1
refused buffer $TMUX set-buffer -b "$bad" data
refused buffer $TMUX set-buffer -b good -n "$bad"
refused buffer $TMUX load-buffer -b "$bad" "$TMP"
refused buffer $TMUX capture-pane -b "$bad"
[ "$($TMUX list-buffers -F '#{buffer_name}')" = good ] ||
	fail "a buffer was made or renamed"

$TMUX kill-server 2>/dev/null
rm -f "$TMP"
exit 0
