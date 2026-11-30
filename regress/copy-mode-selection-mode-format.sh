#!/bin/sh

# The format selection_mode in copy mode is char, word or line, as set by the
# command selection-mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 "printf 'alpha beta\n'; sleep 100" || exit 1
sleep 1
$TMUX copy-mode || exit 1
mode() { $TMUX display -p '#{selection_mode}'; }
[ "$(mode)" = char ] || fail "default: '$(mode)'"
for m in word line char; do
	$TMUX send -X selection-mode $m || exit 1
	[ "$(mode)" = $m ] || fail "$m: '$(mode)'"
done

$TMUX kill-server 2>/dev/null
exit 0
