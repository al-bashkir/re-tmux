#!/bin/sh
# Fails on tmux 3.8 on purpose: the padding cell of a wide character has no width when lines reflow.

# Four wide characters fill a row of 8 columns. When the window gets wider and
# narrower again, each of them must take two columns, not three.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

. ./regress-common.inc

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# screen: the rows of the pane with "/" between them.
screen() { $TMUX capturep -p -t w: | sed '/^$/d' | paste -sd/ -; }

W='\344\270\226\347\225\214\344\270\226\347\225\214'
WIDE=$(printf "$W")
TWO=$(printf '\344\270\226\347\225\214')
# 12 columns hold 6 of the 8 wide characters.

$TMUX new -d -s w -x12 -y8 "printf '$W$W'; sleep 100" || exit 1
wait_for_output "$WIDE$TWO/$TWO" screen || fail "12 columns: '$(screen)'"
$TMUX resize-window -t w: -x8 || exit 1
wait_for_output "$WIDE/$WIDE" screen || fail "8 columns: '$(screen)'"

$TMUX kill-server 2>/dev/null
exit 0
