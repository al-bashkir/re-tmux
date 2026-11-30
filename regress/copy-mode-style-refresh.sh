#!/bin/sh

# Copy mode redraws, and applies the style again to the selection, when a
# style changes: here a user option used by copy-mode-selection-style.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x20 -y5 "printf 'plain text\\n'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g @sel red || exit 1
$TMUX set -g copy-mode-selection-style 'bg=#{@sel}' || exit 1
$TMUX2 new -d -x20 -y5 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
$TMUX send-keys -X start-of-line || exit 1
$TMUX send-keys -X select-line || exit 1
sleep 0.5
line=$($TMUX2 capture-pane -pe | head -1 | cat -v)
case "$line" in
*'[41m'*'plain text'*) ;;
*) fail "selection is not red at the start: $line" ;;
esac

$TMUX set -g @sel blue || exit 1
sleep 0.5
line=$($TMUX2 capture-pane -pe | head -1 | cat -v)
case "$line" in
*'[44m'*'plain text'*) ;;
*) fail "selection did not change to blue: $line" ;;
esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
