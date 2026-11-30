#!/bin/sh

# A regional indicator is one cell wide on its own. Two of them combine into
# one flag that is two cells wide. The Hangul filler U+3164 is ignored.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1

# chk name octal-text cursor-x text
chk() {
	$TMUX respawn-pane -k "printf '\\033[H\\033[J$2'; sleep 100" || exit 1
	sleep 1
	x=$($TMUX display -p '#{cursor_x}')
	text=$($TMUX capturep -p | head -1)
	[ "$x" = "$3" ] || fail "$1: cursor_x $x, want $3"
	[ "$text" = "$4" ] || fail "$1: text '$text', want '$4'"
}

chk one-indicator '\360\237\207\270' 1 '🇸'
chk flag '\360\237\207\270\360\237\207\252' 2 '🇸🇪'
chk after-flag '\360\237\207\270\360\237\207\252Z' 3 '🇸🇪Z'
chk filler 'a\343\205\244b' 2 'ab'
chk filler-after-wide '\360\237\221\215\343\205\244' 2 '👍'

$TMUX kill-server 2>/dev/null
exit 0
