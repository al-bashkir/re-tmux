#!/bin/sh

# A window or session name with a C0 character in it (here ^A) is refused: the
# name stays as it was and a new session is not made.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

bad=$(printf 'a\001b')

$TMUX new -d -x40 -y10 -s s1 -n w1 'sleep 100' || exit 1

$TMUX rename-window "$bad" 2>/dev/null
[ "$($TMUX display -p '#W')" = w1 ] || fail "rename-window: $($TMUX display -p '#W')"

$TMUX rename-session "$bad" 2>/dev/null
[ "$($TMUX display -p '#S')" = s1 ] || fail "rename-session: $($TMUX display -p '#S')"

$TMUX new-session -d -s "$bad" 2>/dev/null && fail "new-session -s accepted it"
[ "$($TMUX list-sessions | wc -l)" -eq 1 ] || fail "a session was made"

$TMUX kill-server 2>/dev/null
exit 0
