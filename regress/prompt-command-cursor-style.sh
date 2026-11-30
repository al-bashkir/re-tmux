#!/bin/sh

# With status-keys vi, the cursor of the command prompt has the style
# prompt-command-cursor-style in command mode and prompt-cursor-style in insert
# mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX -f/dev/null new -d -x80 -y24 cat || exit 1
$TMUX set -g status-keys vi || exit 1
$TMUX set -g prompt-cursor-style bar || exit 1
$TMUX set -g prompt-command-cursor-style underline || fail "no option prompt-command-cursor-style"
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX command-prompt -b "set -g @v '%%'" || exit 1
sleep 1
out=$($TMUX2 display -p '#{cursor_shape}')
[ "$out" = bar ] || fail "insert mode: $out"
$TMUX2 send-keys Escape
sleep 1
out=$($TMUX2 display -p '#{cursor_shape}')
[ "$out" = underline ] || fail "command mode: $out"
$TMUX2 send-keys i
sleep 1
out=$($TMUX2 display -p '#{cursor_shape}')
[ "$out" = bar ] || fail "insert mode again: $out"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
