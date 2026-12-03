#!/bin/sh

# bind-key and unbind-key with a key name that does not exist print
# "unknown key: NAME", and list-keys prints "invalid key: NAME", as tmux 3.8
# does.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
check() {
	expected=$1; shift
	out=$($TMUX "$@" 2>&1)
	[ "$out" = "$expected" ] || fail "$*: got '$out'"
}

$TMUX new -d 'sleep 100' || exit 1
check 'unknown key: NoSuchKey' bind-key NoSuchKey display x
check 'unknown key: NoSuchKey' unbind-key NoSuchKey
check 'unknown key: NoSuchKey' unbind-key -T root NoSuchKey
check 'invalid key: NoSuchKey' list-keys NoSuchKey
$TMUX kill-server 2>/dev/null
exit 0
