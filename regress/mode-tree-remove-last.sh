#!/bin/sh

# Fails on tmux 3.8 on purpose: the targets of a tree mode have the session ID
# When the current item of a mode tree is removed from the end of the list,
# the cursor moves to the new last item and does not jump back to the first.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s s1 -x80 -y24 cat || exit 1
$TMUX new -d -s s2 cat || exit 1
$TMUX new -d -s s3 cat || exit 1
# Select the last session, remove it, then force a rebuild with O (sort order).
(printf 'choose-tree -s "set -g @pick %%%%"\nsend-keys End\n'
 sleep 1
 $TMUX kill-session -t s3
 sleep 1
 printf 'send-keys O\nsend-keys Enter\n'
 sleep 1) | $TMUX -C attach -t s1 >/dev/null
out=$($TMUX show -gv @pick)
$TMUX kill-server 2>/dev/null
[ "$out" = '$1:' ] || { echo "got: $out"; exit 1; }
exit 0
