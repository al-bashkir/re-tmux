#!/bin/sh

# The variables TMUX, LC_ALL, LC_CTYPE and LANG of a client keep their bytes when they are not
# valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: a TMUX that is set (also with bad bytes) makes
# the client UTF-8 and gives the path of the socket if the command line has none; LC_ALL, LC_CTYPE
# and LANG that are set and not empty give the locale, in this order, and the first one that is
# set decides.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
b1=$(printf '\200')
b2=$(printf '\351')
SOCK="$DIR/s$b1.sock"
TMUX="$TEST_TMUX -S $SOCK -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s t 'sleep 100' || fail "new-session failed"

# utf8 NAME WANT VAR=VALUE...: a control client with this environment (and no TMUX, LC_ALL,
# LC_CTYPE and LANG besides it) says whether it is UTF-8.
utf8()
{
	name=$1
	want=$2
	shift 2
	got=$( (echo 'list-clients -F "u=#{client_utf8}"'; sleep 0.3) |
	    env -u TMUX -u LC_ALL -u LC_CTYPE -u LANG "$@" $TMUX -C attach-session -t t 2>&1 |
	    grep -a '^u=' | head -1)
	[ "$got" = "u=$want" ] || fail "$name: got '$got', want 'u=$want'"
}

utf8 none 0 LC_ALL=C
utf8 tmux-ascii 1 LC_ALL=C TMUX=x
utf8 tmux-200 1 LC_ALL=C "TMUX=x$b1"
utf8 tmux-351 1 LC_ALL=C "TMUX=x$b2"
# A variable that is empty is the same as one that is not set.
utf8 empty-first 1 LC_ALL= LANG=C.UTF-8
utf8 empty-second 1 LC_ALL= LC_CTYPE= LANG=C.UTF-8
utf8 all-200 1 "LC_ALL=x$b1.UTF-8"
utf8 all-351 1 "LC_ALL=x$b2.UTF-8"
utf8 ctype-200 1 "LC_CTYPE=x$b1.UTF-8"
utf8 lang-200 1 "LANG=x$b1.UTF-8"
# The first of the three that is set decides, also when its value has bytes.
utf8 first-200 0 "LC_ALL=x$b1" LANG=C.UTF-8
utf8 first-351 0 "LC_CTYPE=x$b2" LANG=C.UTF-8

# The path of the socket in TMUX is used when the command line has none.
got=$(env "TMUX=$SOCK,1,0" "$TEST_TMUX" -f/dev/null list-sessions -F '#{session_name}' 2>&1)
[ "$got" = t ] || fail "socket: got '$(printf '%s' "$got" | cat -v)', want 't'"
exit 0
