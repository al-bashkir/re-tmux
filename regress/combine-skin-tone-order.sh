#!/bin/sh
# Fails on tmux 3.8 on purpose: a character joins the skin tone before it there.

# A skin tone modifier combines with the character before it: the pair is one
# cell of width 2, so the cursor is at column 2 after it. A character does not
# combine with a modifier before it: these are two cells, and the cursor is at
# column 4. The dancer U+1F483 takes a modifier.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1

# chk name first second column: write the first character, then the second one
# at the column after it. The cursor must be at column.
chk() {
	$TMUX respawn-pane -k "printf '\\033[H\\033[J$2\\033[1;3H$3'; sleep 100" || exit 1
	sleep 1
	x=$($TMUX display -p '#{cursor_x}')
	[ "$x" = "$4" ] || fail "$1: cursor_x $x, want $4"
}

thumb='\360\237\221\215'
dancer='\360\237\222\203'
tone='\360\237\217\273'
chk thumb-tone "$thumb" "$tone" 2
chk tone-thumb "$tone" "$thumb" 4
chk dancer-tone "$dancer" "$tone" 2
chk tone-dancer "$tone" "$dancer" 4

$TMUX kill-server 2>/dev/null
exit 0
