#!/bin/sh

# The pane-* hooks must exist under their tmux names and must run.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
for h in pane-focus-in pane-focus-out pane-mode-changed pane-set-clipboard \
	pane-title-changed; do
	$TMUX set-hook -g $h 'display -p x' || exit 1
done

$TMUX set-hook -g pane-title-changed 'set -g @hooked yes' || exit 1
$TMUX select-pane -T newtitle || exit 1
sleep 1
[ "$($TMUX show -gv @hooked)" = "yes" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
