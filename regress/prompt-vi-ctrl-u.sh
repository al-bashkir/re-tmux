#!/bin/sh

# With status-keys vi, C-u in insert mode at the command prompt deletes to the
# start of the line, as with emacs keys. It must not be inserted as a key.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX set -g status-keys vi || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
$TMUX command-prompt -b "set -g @v '%%'" || exit 1
sleep 1
$TMUX2 send-keys abc C-u def Enter
sleep 1
v=$($TMUX show -gv @v)

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$v" = def ] || { echo "@v: $v"; exit 1; }
exit 0
