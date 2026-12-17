#!/bin/sh

. ./regress-common.inc

# show-messages -T describes a string capability of the terminal with
# strnvis into a buffer of 128 bytes. tmux 3.8 writes at most 127 bytes (and
# the NUL), and does not write a part of an encoded character (such as \033).
# A long capability (terminal-overrides) must not overflow the buffer.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

stop() { stop_server $TMUX2; stop_server $TMUX; }
stop

fail() { echo "$1"; stop; exit 1; }

# describe VALUE: the description of the smso capability when
# terminal-overrides sets it to VALUE.
describe() {
	stop
	$TMUX new -d -x80 -y24 cat || exit 1
	$TMUX set -s -a terminal-overrides ",*:smso=$1" || exit 1
	$TMUX2 new -d -x80 -y24 "env TERM=screen $TMUX attach" || exit 1
	n=0
	while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "no client"
		sleep 0.1
	done
	$TMUX show-messages -T | grep ': smso: (string) ' | sed 's/.*(string) //'
}

# check NAME VALUE LENGTH: the description has LENGTH bytes.
check() {
	out=$(describe "$2") || exit 1
	got=$(printf %s "$out" | wc -c)
	[ "$got" -eq "$3" ] || fail "$1: $got bytes, not $3: '$out'"
	$TMUX display -p ok >/dev/null 2>&1 || fail "$1: the server exited"
}

rep() { n=$2; s=; while [ $n -gt 0 ]; do s="$s$1"; n=$((n - 1)); done; printf %s "$s"; }

# A short capability is complete.
out=$(describe 'a\E[1mb') || exit 1
[ "$out" = 'a\033[1mb' ] || fail "short: '$out'"

# 200 bytes that need no encoding: the first 127.
check long-plain "$(rep a 200)" 127
out=$(describe "$(rep a 200)") || exit 1
[ "$out" = "$(rep a 127)" ] || fail "long-plain: wrong text"

# Encoded bytes (4 bytes each): 31 of them fit (124 bytes), the 32nd does not.
check long-escape "$(rep '\E' 60)" 124
out=$(describe "$(rep '\E' 60)") || exit 1
[ "$out" = "$(rep '\033' 31)" ] || fail "long-escape: wrong text"

# The encoded character that does not fit at the end is not written, not even
# a part of it: 124 bytes and then \033 (4 bytes) would make 128.
check edge-124 "$(rep a 124)"'\E\Eb' 124
check edge-123 "$(rep a 123)"'\E\Eb' 127
check edge-126 "$(rep a 126)"'\Eb' 126

stop
exit 0
