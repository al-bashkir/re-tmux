#!/bin/sh

# A bracketed paste is written to the pane as received, but the start and end
# keys themselves are dropped if the pane has not asked for bracketed paste.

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

# The terminal sends a bracketed paste (after two fast keys, so the end is also
# taken as a paste) although the pane did not ask for it.
$TMUX2 send-keys -H 78 79 1b 5b 32 30 30 7e 61 62 63 1b 5b 32 30 31 7e || exit 1
sleep 1

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$(cat "$OUT")" = xyabc ] || { od -c "$OUT"; exit 1; }
exit 0
