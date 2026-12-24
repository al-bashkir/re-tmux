#!/bin/sh
# Fails on tmux 3.8 on purpose: it doubles a backslash in a name.

# Buffer names are cleaned as other names are: set-buffer -b and set-buffer -n
# (rename) refuse a name with a control character ("invalid buffer name") and
# keep a backslash.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x20 -y5 cat || exit 1

bad=$(printf 'a\001b')
out=$($TMUX set-buffer -b "$bad" data 2>&1)
case "$out" in
'invalid buffer name: '*) ;;
*) fail "set-buffer with a control character: $out" ;;
esac
[ -z "$($TMUX list-buffers 2>/dev/null)" ] || fail "buffer made: $($TMUX list-buffers)"

$TMUX set-buffer -b good data || exit 1
out=$($TMUX set-buffer -b good -n "$bad" 2>&1)
case "$out" in
'invalid buffer name: '*) ;;
*) fail "rename to a control character: $out" ;;
esac
[ "$($TMUX list-buffers -F '#{buffer_name}')" = good ] || fail "buffer renamed"

$TMUX set-buffer -b good -n 'a\b' || fail "rename with a backslash"
[ "$($TMUX list-buffers -F '#{buffer_name}')" = 'a\b' ] ||
	fail "rename with a backslash: $($TMUX list-buffers -F '#{buffer_name}')"
$TMUX set-buffer -b 'c\d' data || fail "set-buffer with a backslash"
[ "$($TMUX list-buffers -F '#{buffer_name}' | sort | tail -1)" = 'c\d' ] ||
	fail "set-buffer with a backslash: $($TMUX list-buffers -F '#{buffer_name}')"

$TMUX kill-server 2>/dev/null
exit 0
