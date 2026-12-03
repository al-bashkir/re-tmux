#!/bin/sh

# The search_match format of a match with wide characters has the characters
# only: the padding cell after each of them is not text.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -u -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 "printf '\\344\\275\\240\\345\\245\\275x\\n'; cat" || exit 1
$TMUX set -g mode-keys vi || exit 1
sleep 1

$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line
$TMUX send-keys -X search-forward 'x'
got=$($TMUX display -p '#{search_match}')
[ "$got" = x ] || { echo "x: '$got'"; exit 1; }

$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line
$TMUX send-keys -X search-forward "$(printf '\344\275\240\345\245\275')"
got=$($TMUX display -p '#{search_match}')
want=$(printf '\344\275\240\345\245\275')
[ "$got" = "$want" ] || { echo "wide: '$got'"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
