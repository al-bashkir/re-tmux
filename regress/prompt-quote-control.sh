#!/bin/sh

# C-v at the command prompt quotes the next key so that control characters can
# be entered. A pending quote is shown as ^ and a control character as ^A. The
# cursor moves over wide characters by their width.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
$TMUX2 send-keys C-b :
sleep 1
$TMUX2 send-keys x C-v
sleep 1
quoting=$($TMUX2 capture-pane -p|tail -1)
$TMUX2 send-keys C-a
sleep 1
quoted=$($TMUX2 capture-pane -p|tail -1)

$TMUX2 send-keys C-u
sleep 1
$TMUX2 send-keys -l 'あx'
sleep 1
cursor=$($TMUX2 display -p '#{cursor_x}')

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$quoting" = ":x^" ] || { echo "quoting: $quoting"; exit 1; }
[ "$quoted" = ":x^A" ] || { echo "quoted: $quoted"; exit 1; }
[ "$cursor" = 4 ] || { echo "cursor: $cursor"; exit 1; }
exit 0
