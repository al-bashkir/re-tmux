#!/bin/sh

# show-environment lists the variables in strcmp order: by byte value, so
# upper case before lower case, and bytes of 0x80 and above after ASCII.
# A variable that was removed with -r shows as -NAME in the same order.
# This is what tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

# Set in an order that is not the sorted order.
for n in bB a "a$(printf '\377')" "a$(printf '\303\251')" aZ _x Bb B b "a$(printf '\200')"; do
	$TMUX setenv "$n" v || fail "setenv $n"
done
$TMUX setenv -r "r$(printf '\377')" || fail "setenv -r"
$TMUX setenv -h "h$(printf '\200')" w || fail "setenv -h"

# Only the names set here: the session environment can hold others.
out=$($TMUX showenv | grep -a -e '^B' -e '^_x' -e '^a' -e '^b' -e '^-r' | od -An -c)
want=$(printf 'B=v\nBb=v\n_x=v\na=v\naZ=v\na\200=v\na\303\251=v\na\377=v\nb=v\nbB=v\n-r\377\n' | od -An -c)
[ "$out" = "$want" ] || fail "showenv: got '$out', want '$want'"

# -h shows only the hidden ones.
out=$($TMUX showenv -h | grep -a '^h' | od -An -c)
want=$(printf 'h\200=w\n' | od -An -c)
[ "$out" = "$want" ] || fail "showenv -h: got '$out', want '$want'"

$TMUX kill-server 2>/dev/null
exit 0
