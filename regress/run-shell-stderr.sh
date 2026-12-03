#!/bin/sh

# run-shell -E shows the standard error of the command with its standard
# output. Without -E the standard error is discarded.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d || exit 1

out=$($TMUX run-shell 'echo out; echo err >&2')
[ "$out" = "out" ] || fail "without -E: $out"

out=$($TMUX run-shell -E 'echo out; echo err >&2')
[ "$out" = "out
err" ] || fail "with -E: $out"

out=$($TMUX run-shell -E 'echo err >&2')
[ "$out" = "err" ] || fail "only stderr: $out"

# Also in the background, to the pane.
$TMUX run-shell -b -E -t: 'echo background-err >&2' || exit 1
sleep 1
$TMUX display -p '#{pane_mode}' | grep -q view-mode || fail "no view mode"
$TMUX capture-pane -p -M | grep -q background-err || fail "no stderr in the view"

$TMUX kill-server 2>/dev/null
exit 0
