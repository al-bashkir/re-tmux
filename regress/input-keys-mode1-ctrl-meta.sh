#!/bin/sh

# In extended keys mode 1, Ctrl+Meta keys with a standard representation are
# sent as ESC followed by the control character, not as an extended key.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

# The application asks for mode 1 after extended-keys is set (below).
$TMUX -f/dev/null new -d -x40 -y5 "sleep 1; stty -isig -echo; printf '\\033[>4;1m'; cat -v" || exit 1
$TMUX set -g extended-keys on
sleep 2
$TMUX send-keys C-M-b
$TMUX send-keys M-a
$TMUX send-keys Enter
sleep 1
out=$($TMUX capturep -p|head -1)
$TMUX kill-server 2>/dev/null
[ "$out" = "^[^B^[a" ] || { echo "got: $out"; exit 1; }
exit 0
