#!/bin/sh

# A start directory (-c) that is empty after the format expansion is the
# directory of the client, without a "/" at the end.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

cd /tmp || exit 1
$TMUX new -d -c /tmp || exit 1
got=$($TMUX new-window -c '' -P -F '[#{pane_start_path}]')
[ "$got" = "[/tmp]" ] || fail "empty: $got"
got=$($TMUX new-window -c 'sub' -P -F '[#{pane_start_path}]')
[ "$got" = "[/tmp/sub]" ] || fail "relative: $got"

$TMUX kill-server 2>/dev/null
exit 0
