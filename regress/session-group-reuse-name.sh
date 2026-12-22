#!/bin/sh

# Fails on tmux 3.8 on purpose: a new group could join an older group by name.

# A new group gets a new name when a group has the name of its first session.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

group() { $TMUX display-message -p -t "=$1:" '#{session_group}'; }

# Group "foo" stays after its first session.
$TMUX new-session -d -sfoo 'exec sleep 100' || exit 1
$TMUX new-session -d -sbar -t foo || exit 1
$TMUX kill-session -t =foo || exit 1
$TMUX new-session -d -sfoo 'exec sleep 100' || exit 1

$TMUX new-session -d -sbaz -t =foo || exit 1
v=$(group baz)
[ "$v" = foo-1 ] || fail "group of baz: $v"
v=$(group foo)
[ "$v" = foo-1 ] || fail "group of foo: $v"
v=$(group bar)
[ "$v" = foo ] || fail "group of bar: $v"

$TMUX kill-server 2>/dev/null
exit 0
