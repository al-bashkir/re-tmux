#!/bin/sh

# A pane in copy mode always writes its updates to the client inside a
# synchronized update (CSI ? 2026 h), also when it is the active pane, since
# copy mode almost always moves the cursor (tmux 5b54c7d41a "Always use
# synchronized updates in copy mode").

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp -u)
trap "rm -f $OUT" 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'printf "ABCDEFGH\r\n12345678"; sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -as terminal-features '*:sync' || exit 1
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
$TMUX2 set -g status off || exit 1
sleep 1

SYNC=$(printf '\033[?2026h')
$TMUX copy-mode || exit 1
sleep 0.5
$TMUX2 pipe-pane -O -t a "cat >$OUT" || exit 1
sleep 0.2

$TMUX send-keys -X cursor-left || exit 1
$TMUX send-keys -X cursor-down || exit 1
sleep 0.5
grep -qF "$SYNC" $OUT || fail "no synchronized update for the active pane in copy mode"

$TMUX2 pipe-pane -t a
exit 0
