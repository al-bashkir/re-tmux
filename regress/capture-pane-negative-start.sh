#!/bin/sh

# capture-pane -S and -E with a negative line inside the history count back
# from the top of the visible screen. This must not overflow (it crashed the
# server in debug builds when the history held at least that many lines).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y5 "seq 1 20; cat" || exit 1
sleep 1
out=$($TMUX capture-pane -p -S -3 -E -1 | tr '\n' ' ')
$TMUX has || { echo "server died"; exit 1; }
$TMUX kill-server 2>/dev/null

# 20 lines on a 5 line pane: the screen shows 17-20 (and the cursor line),
# so the three history lines above it are 14, 15 and 16.
[ "$out" = "14 15 16 " ] || { echo "captured: [$out]"; exit 1; }
exit 0
