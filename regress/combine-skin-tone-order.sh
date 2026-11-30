#!/bin/sh

# A skin tone modifier combines with the character before it, and a character
# that takes a modifier combines with a modifier before it. The pair is one
# cell of width 2, so the cursor is at column 2 after it. The dancer U+1F483
# takes a modifier.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1

# chk name first second: write the first character, then the second one at the
# column after it.
chk() {
	$TMUX respawn-pane -k "printf '\\033[H\\033[J$2\\033[1;3H$3'; sleep 100" || exit 1
	sleep 1
	x=$($TMUX display -p '#{cursor_x}')
	[ "$x" = 2 ] || fail "$1: cursor_x $x, want 2"
}

thumb='\360\237\221\215'
dancer='\360\237\222\203'
tone='\360\237\217\273'
chk thumb-tone "$thumb" "$tone"
chk tone-thumb "$tone" "$thumb"
chk dancer-tone "$dancer" "$tone"
chk tone-dancer "$tone" "$dancer"

$TMUX kill-server 2>/dev/null
exit 0
