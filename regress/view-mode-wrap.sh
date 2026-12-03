#!/bin/sh

# Output of run-shell shown in view mode wraps at the width of the pane and is
# not cut off.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 "cat" || exit 1
long=0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
$TMUX run-shell -t 0 "echo $long; echo short" || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_mode}')" = "view-mode" ] || { echo "no view mode"; exit 1; }

# The long line takes three rows and is joined again by -J.
got=$($TMUX capture-pane -p -J -M -t 0 | grep -v '^$')
want=$(printf '%s\nshort' "$long")
[ "$got" = "$want" ] || { echo "got:"; echo "$got"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
