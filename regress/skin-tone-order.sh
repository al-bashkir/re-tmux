#!/bin/sh
# Fails on tmux 3.8 on purpose: a skin tone joins only the emoji before it.

# A skin tone modifier after a hand makes one character with it. Before a hand
# the two stay separate, so they take four columns and the Z is in column 4.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

. ./regress-common.inc

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

HAND='\360\237\221\213'
TONE='\360\237\217\275'

# cursor NAME OUTPUT WANT: the cursor column after OUTPUT.
cursor() {
	$TMUX new -d -s "$1" -x20 -y4 "printf '$2Z\033]2;DONE\007'; sleep 100" || exit 1
	wait_for_output DONE $TMUX display -p -t "$1:" '#{pane_title}' ||
		fail "$1: no output"
	out=$($TMUX display -p -t "$1:" '#{cursor_x}')
	[ "$out" = "$3" ] || fail "$1: cursor_x is $out, want $3"
}

cursor after "$HAND$TONE" 3
cursor before "$TONE$HAND" 5

$TMUX kill-server 2>/dev/null
exit 0
