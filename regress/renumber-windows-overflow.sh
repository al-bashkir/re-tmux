#!/bin/sh

# Renumbering windows near INT_MAX must not overflow the index. If the
# windows do not all fit from base-index, leave them alone, as master.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
trap "rm -f $TMP" 0 1 15
cat <<EOC >$TMP
set -g base-index 2147483646
set -g renumber-windows on
EOC

$TMUX -f$TMP new -d -s a || exit 1
$TMUX neww -d -t a || exit 1
$TMUX neww -d -t a || exit 1
$TMUX neww -d -t a || exit 1
# Indexes are 2147483646 2147483647 0 1 here; 3 windows do not fit from
# 2147483646, so the renumber after the kill changes nothing.
$TMUX killw -t a:2147483647
[ "$($TMUX lsw -t a -F '#{window_index}' | tr '\n' ' ')" = "0 1 2147483646 " ] || exit 1

# Three windows fit exactly from 2147483645.
$TMUX set -g base-index 2147483645 || exit 1
$TMUX movew -r -t a
[ "$($TMUX lsw -t a -F '#{window_index}' | tr '\n' ' ')" = "2147483645 2147483646 2147483647 " ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
