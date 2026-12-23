#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 opens /dev/null for the command for writing only.

# Without -O the standard input of the command of pipe-pane is /dev/null, and the
# command can read it: it gets the end of the file and not an error.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
OUT=$(mktemp) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -f "$OUT"' EXIT

$TMUX new-session -d 'sleep 60' || exit 1
$TMUX pipe-pane -I "cat >/dev/null 2>&1; echo \"status \$?\" >'$OUT'" || exit 1
wait_until grep -q status "$OUT" || { echo "no status"; exit 1; }
[ "$(cat "$OUT")" = "status 0" ] || { echo "got: $(cat "$OUT")"; exit 1; }
exit 0
