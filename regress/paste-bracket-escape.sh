#!/bin/sh

# An Escape just before the start of a bracketed paste is the Escape key, not
# the Meta modifier of the paste start key: the pane gets the Escape and the
# paste without its start and end keys.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

$TMUX -f/dev/null new -d -x40 -y10 "stty raw -echo; cat >$OUT" || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
$TMUX set -g assume-paste-time 500 || exit 1
sleep 1

$TMUX2 send-keys -H 78 79 1b 1b 5b 32 30 30 7e 61 62 63 1b 5b 32 30 31 7e || exit 1
sleep 1

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
printf 'xy\033abc' | cmp -s - "$OUT" || { od -c "$OUT"; exit 1; }
exit 0
