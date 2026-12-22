#!/bin/sh

# CSI ? 1049 l restores the cursor that CSI ? 1049 h saved, also when the
# screen is smaller now and CSI ? 1047 h entered the alternate screen. The row
# must stay inside the screen.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

. ./regress-common.inc

DIR=$(mktemp -d) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -f "$DIR/go"; rmdir "$DIR"' 0 1 15

fail() { echo "$1"; exit 1; }

# Save the cursor in row 24, leave, and enter again without a save when the
# window has 10 rows.
$TMUX new -d -s a -x80 -y24 "printf '\033[24;1H\033[?1049h\033[?1049l\033]2;ONE\007'
	while [ ! -f $DIR/go ]; do sleep 0.05; done
	printf '\033[?1047h\033[?1049lafter\033]2;TWO\007'; sleep 100" || exit 1
wait_for_output ONE $TMUX display -p -t a: '#{pane_title}' || fail "first part"
$TMUX resize-window -t a: -y10 || exit 1
: >"$DIR/go"
wait_for_output TWO $TMUX display -p -t a: '#{pane_title}' || fail "second part"
[ "$($TMUX display -p -t a: '#{cursor_y}')" = 9 ] ||
	fail "cursor_y is $($TMUX display -p -t a: '#{cursor_y}')"
exit 0
