#!/bin/sh

# While a command prompt is open the panes are frozen (what a pane prints is
# not shown); command-prompt -C does not freeze them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# run $flags $word: a pane that prints $word 2 seconds from now, with a
# prompt open from the start. Prints 1 if the outer terminal shows the word.
run()
{
	$TMUX new -d -x40 -y10 "sleep 2; echo $2; sleep 100" || exit 1
	$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
	sleep 1
	$TMUX command-prompt $1 -b 'display-message x' || fail "command-prompt $1"
	sleep 3
	$TMUX2 capture-pane -p | grep -c "$2"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
}

[ "$(run -C NOFREEZE)" = 1 ] || fail "-C: the pane output is not shown"
[ "$(run -N FROZEN)" = 0 ] || fail "no -C: the pane output is shown"

exit 0
