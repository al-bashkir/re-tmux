#!/bin/sh

# A clear of the whole screen (Ctrl+L in a shell) moves only the used lines of the screen into the
# history (scroll-on-clear), not the empty lines below them. A clear of an empty screen moves
# nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

fail() { echo "$1"; stop_server $TMUX; exit 1; }

# clear_screen SEQUENCE LINE HISTORY: print the sequence and LINE, then the history has HISTORY
# lines.
clear_screen() {
	printf "$1$2" >"$TTY" || fail "cannot write to the pane"
	n=0
	while :; do
		got=$($TMUX display -p '#{history_size}')
		[ "$($TMUX capturep -p | head -1)" = "$2" ] && [ "$got" = "$3" ] && return
		n=$((n + 1))
		[ $n -le 100 ] || fail "$2: $got lines in the history, not $3"
		sleep 0.05
	done
}

stop_server $TMUX
$TMUX new -d -x40 -y10 'stty -echo; exec cat' || exit 1
TTY=$($TMUX display -p '#{pane_tty}')

clear_screen '\033[H\033[J' first 0
printf '\r\nsecond' >"$TTY"
# Two lines are in use: they go to the history, the eight empty lines do not.
clear_screen '\033[H\033[J' third 2
clear_screen '\033[H\033[2J' fourth 3
clear_screen '\033[H\033[J' fifth 4
want=$(printf 'first\nsecond\nthird\nfourth\nfifth')
got=$($TMUX capturep -p -S -)
[ "$got" = "$want" ] || fail "the history has other lines: $got"

stop_server $TMUX
exit 0
