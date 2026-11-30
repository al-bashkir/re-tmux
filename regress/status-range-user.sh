#!/bin/sh

# Drawing a status line with a user range (#[range=user|...]) must not
# crash the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null
TMUX2="$TEST_TMUX -Ltest2"
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX set -g status-format[0] '#[range=user|abc]x#[norange]' || exit 1
$TMUX2 -f/dev/null new -d "$TMUX attach" || exit 1
sleep 2
$TMUX has || exit 1
[ "$($TMUX list-clients | wc -l)" -eq 1 ] || exit 1

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
