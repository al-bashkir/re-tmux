#!/bin/sh
# Fails on tmux 3.8 on purpose: list-windows and list-panes give the count there

# #{line} is the index of the line in list-sessions, list-windows and
# list-panes (from 0, for each sorted list).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
check() {
	got=$($TMUX "$@" | tr '\n' ' ')
	[ "$got" = "$want" ] || fail "$*: '$got', expected '$want'"
}

$TMUX new -d -s a -x80 -y24 || exit 1
$TMUX new -d -s b -x80 -y24 || exit 1
$TMUX neww -d -t a: || exit 1
$TMUX neww -d -t a: || exit 1
$TMUX splitw -d -t a:0 || exit 1

want='0 1 '; check ls -F '#{line}'
want='0 1 2 '; check lsw -t a -F '#{line}'
want='0 1 2 3 '; check lsw -a -F '#{line}'
want='0 1 '; check lsp -t a:0 -F '#{line}'
want='0 1 0 0 0 '; check lsp -a -F '#{line}'

$TMUX kill-server 2>/dev/null
exit 0
