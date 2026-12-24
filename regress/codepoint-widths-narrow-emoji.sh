#!/bin/sh
# Fails on tmux 3.8 on purpose: U+261D, U+26F9, U+270C and U+270D are now one column wide.

# U+261D, U+26F9, U+270C and U+270D are one column wide by default, U+270A and
# U+270B are two. All of them take a skin tone modifier after them: the pair is
# one cell of width 2.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

stop_server $TMUX
$TMUX new -d -x40 -y10 cat || exit 1

# chk name text x: write the text, the cursor is at column x after it.
chk() {
	$TMUX respawn-pane -k "printf '\\033[H\\033[J$2|'; sleep 100" || exit 1
	wait_for_text "|" $TMUX capture-pane -p || fail "$1: no output"
	x=$($TMUX display -p '#{cursor_x}')
	[ "$x" = $(($3 + 1)) ] || fail "$1: cursor_x $((x - 1)), want $3"
}

tone='\360\237\217\273'
for c in '261D \342\230\235' '26F9 \342\233\271' '270C \342\234\214' \
    '270D \342\234\215'; do
	set -- $c
	chk "U+$1" "$2" 1
	chk "U+$1 tone" "$2$tone" 2
done
chk "U+270A" '\342\234\212' 2
chk "U+270B" '\342\234\213' 2

$TMUX kill-server 2>/dev/null
exit 0
