#!/bin/sh

# #{line} as tmux 3.8 sets it: list-sessions gives the index of the line;
# list-windows and list-panes give the number of lines (the count of the
# sorted list) on every line.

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
want='3 3 3 '; check lsw -t a -F '#{line}'
want='4 4 4 4 '; check lsw -a -F '#{line}'
want='2 2 '; check lsp -t a:0 -F '#{line}'
want='2 2 1 1 1 '; check lsp -a -F '#{line}'

$TMUX kill-server 2>/dev/null
exit 0
