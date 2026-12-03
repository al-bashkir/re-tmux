#!/bin/sh

# copy-mode-current-line-style is the style of the line with the cursor in copy
# mode (tmux abd2f3a9a5): the line has it, it moves with the cursor and with a
# scroll, and the default leaves the lines as they are.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The rows (counted from 1) of the outer screen that have a red background.
styled() {
	sleep 0.5
	$TMUX2 capture-pane -p -e | grep -n "$(printf '\033')\[[0-9;]*41" | cut -d: -f1 | tr '\n' ' '
}

$TMUX new -d -x20 -y6 'seq 1 20; cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x20 -y6 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

[ "$($TMUX show -gwv copy-mode-current-line-style)" = default ] || fail "default is not default"
$TMUX set -g copy-mode-current-line-style 'bg=red' || fail "option refused"

$TMUX copy-mode || fail "copy-mode"
[ "$(styled)" = "6 " ] || fail "cursor on the last row: '$(styled)'"
$TMUX send-keys -X cursor-up || fail "cursor-up"
[ "$(styled)" = "5 " ] || fail "after cursor-up: '$(styled)'"
$TMUX send-keys -X history-top || fail "history-top"
[ "$(styled)" = "1 " ] || fail "cursor on the first row: '$(styled)'"
$TMUX send-keys -X cursor-down || fail "cursor-down"
[ "$(styled)" = "2 " ] || fail "after cursor-down: '$(styled)'"
$TMUX send-keys -X scroll-down || fail "scroll-down"
[ "$(styled)" = "2 " ] || fail "after scroll-down: '$(styled)'"
$TMUX send-keys -X scroll-up || fail "scroll-up"
[ "$(styled)" = "2 " ] || fail "after scroll-up: '$(styled)'"

# With the default style nothing is changed.
$TMUX set -g copy-mode-current-line-style default || fail "default refused"
$TMUX send-keys -X cancel || fail "cancel"
$TMUX copy-mode || fail "copy-mode 2"
$TMUX send-keys -X cursor-up || fail "cursor-up 2"
[ -z "$(styled)" ] || fail "default style: '$(styled)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
