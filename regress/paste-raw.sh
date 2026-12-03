#!/bin/sh

# A bracketed paste is written to the pane as it was received. Text in it that
# looks like an extended key (here C-a as CSI u) must not be turned into that
# key on the way.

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
sleep 1
$TMUX2 set-buffer "$(printf 'a\033[97;5ub')" || exit 1
$TMUX2 paste-buffer -p || exit 1
sleep 1

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
grep -q '97;5ub' "$OUT" || { od -c "$OUT"; exit 1; }
exit 0
