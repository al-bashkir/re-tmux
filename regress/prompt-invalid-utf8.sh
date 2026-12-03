#!/bin/sh

# Bytes that are not valid UTF-8 typed in a prompt are ignored (a byte of
# 0x80 or more that does not start a character is a key, but not a character)
# and do not stop the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The prompt is the last line of the outer screen.
line() { $TMUX2 capture-pane -p | tail -1; }

$TMUX new -d -x60 -y10 cat || exit 1
# An Escape that ends a prompt must not be taken with the keys that come next.
$TMUX set -s escape-time 0 || exit 1
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# $1: the bytes (printf format) typed between ab and cd.
t() {
	$TMUX command-prompt -b -p '>' || fail "command-prompt"
	sleep 0.5
	$TMUX2 send-keys -l ab
	$TMUX2 send-keys -l "$(printf "$1")"
	$TMUX2 send-keys -l cd
	sleep 0.5
	$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by '$1'"
	got=$(line)
	$TMUX2 send-keys Escape
	sleep 1
	[ "$got" = "> abcd" ] || fail "'$1': '$got', want '> abcd'"
}

t '\377'
t '\300\200'
t '\355\240\200'
t '\200'
t '\303'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
