#!/bin/sh

# The environment of a pane has TMUX (the socket path, the server pid and the
# session ID) and TERM (the default-terminal option). Bytes that are not valid
# UTF-8 (here 0x80) in the socket path or in the option are kept, as in
# tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
dir=$(mktemp -d "${TMUX_TMPDIR:-/tmp}/envb.XXXXXX") || exit 1
sock="$dir/s$(printf '\200')"
TMUX="$TEST_TMUX -f/dev/null -S $sock"

cleanup() { $TMUX kill-server 2>/dev/null; rm -rf "$dir"; }
fail() { echo "$1"; cleanup; exit 1; }

$TMUX new -d -s a 'sleep 100' || fail "new"
pid=$($TMUX display -p '#{pid}')
term=$(printf 'scr\200een')
$TMUX set -g default-terminal "$term" || fail "default-terminal"

$TMUX new-window -t a "printf %s \"\$TMUX\" > $dir/tmux.out; printf %s \"\$TERM\" > $dir/term.out; sleep 100" ||
	fail "new-window"
n=0
while [ ! -s "$dir/term.out" ] || [ ! -s "$dir/tmux.out" ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no output of the pane"
	sleep 0.1
done

[ "$(cat "$dir/term.out")" = "$term" ] || fail "TERM: '$(od -c "$dir/term.out" | head -2)'"
[ "$(cat "$dir/tmux.out")" = "$sock,$pid,0" ] || fail "TMUX: '$(od -c "$dir/tmux.out" | head -3)'"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
cleanup
exit 0
