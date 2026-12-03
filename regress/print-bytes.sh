#!/bin/sh

# A message that command output prints keeps its bytes, also when they are
# not valid UTF-8, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

bad=$(printf 'a\377b')
want=$(printf 'a\377b\n' | od -An -c)

$TMUX new -d 'sleep 100' || exit 1

out=$($TMUX display -p "$bad" | od -An -c)
[ "$out" = "$want" ] || fail "display -p: got '$out', want '$want'"

# A bad byte at the start of the message stays too.
bad2=$(printf '\377x')
want2=$(printf '\377x\n' | od -An -c)
out=$($TMUX display -p "$bad2" | od -An -c)
[ "$out" = "$want2" ] || fail "display -p: got '$out', want '$want2'"

$TMUX kill-server 2>/dev/null
exit 0
