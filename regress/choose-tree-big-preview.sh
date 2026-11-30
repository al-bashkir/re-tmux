#!/bin/sh

# choose-tree -N starts without the preview and -NN with a larger one. The v key
# cycles normal, off, big. The preview starts at its top border, found here in
# an outer server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The row of the top border of the preview, or none.
row() { $TMUX2 capture-pane -p -t0 | grep -n '^┌' | cut -d: -f1 | head -1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d cat || exit 1
$TMUX neww -d cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

$TMUX choose-tree || exit 1
sleep 1
normal=$(row)
[ -n "$normal" ] || fail "no normal preview"
$TMUX send-keys v
sleep 1
[ -z "$(row)" ] || fail "off: '$(row)'"
$TMUX send-keys v
sleep 1
big=$(row)
# The bigger preview starts higher up.
[ -n "$big" ] && [ "$big" -lt "$normal" ] || fail "big: '$big', normal: '$normal'"
$TMUX send-keys v
sleep 1
[ "$(row)" = "$normal" ] || fail "normal again: '$(row)'"
$TMUX send-keys q

$TMUX choose-tree -N || exit 1
sleep 1
[ -z "$(row)" ] || fail "-N: '$(row)'"
$TMUX send-keys q

$TMUX choose-tree -NN || exit 1
sleep 1
[ "$(row)" = "$big" ] || fail "-NN: '$(row)', big: '$big'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
