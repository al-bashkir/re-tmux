#!/bin/sh

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMP=$(mktemp)
trap "rm -f $TMP" 0 1 15
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null \
	  set -g remain-on-exit on \; \
	  set -g remain-on-exit-format '' \; \
      new -d -- cat UTF-8-test.txt
# Wait for cat to finish (remain-on-exit keeps the dead pane); a fixed sleep
# is too short on a busy machine.
i=0
while [ $i -lt 100 ] && [ "$($TMUX display -p '#{pane_dead}')" != 1 ]; do
	sleep 0.1
	i=$((i + 1))
done
$TMUX capturep -pCeJS- >$TMP
$TMUX kill-server

cmp -s $TMP utf8-test.result || exit 1
exit 0
