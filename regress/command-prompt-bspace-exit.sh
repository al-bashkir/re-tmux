#!/bin/sh

# command-prompt -e closes the prompt when Backspace is pressed on an empty
# prompt. Without -e the prompt stays open.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# prompt FLAGS: open a prompt, press Backspace, and say if the prompt is shown.
prompt() {
	$TMUX command-prompt -b $1 -p 'xprompt:' 'display-message %%' || exit 1
	sleep 0.5
	$TMUX2 capture-pane -p | grep -q xprompt: || fail "prompt $1 not shown"
	$TMUX2 send-keys BSpace
	sleep 0.5
	$TMUX2 capture-pane -p | grep -q xprompt:
}

prompt -e && fail "prompt -e still open after Backspace"
prompt -F || fail "prompt closed without -e"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
