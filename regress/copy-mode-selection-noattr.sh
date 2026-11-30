#!/bin/sh

# In a copy mode selection, noattr in mode-style drops the attributes of the
# text (italics) but keeps the attributes of the style itself (bold), whatever
# the order of the attributes in the style.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x20 -y5 "printf '\\033[3mslanted text\\033[0m\\n'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mode-style 'bold,noattr,bg=blue' || exit 1
$TMUX2 new -d -x20 -y5 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
$TMUX send-keys -X start-of-line || exit 1
$TMUX send-keys -X select-line || exit 1
sleep 0.5
line=$($TMUX2 capture-pane -pe | head -1 | cat -v)
case "$line" in
*'[1m'*'slanted text'*) ;;
*) fail "bold of the style lost: $line" ;;
esac
case "$line" in
*'[3m'*) fail "italics of the text kept: $line" ;;
esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
