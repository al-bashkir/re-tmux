#!/bin/sh

# message-command-style is the inverse of message-style (tmux ec3c65122f): the
# command prompt in vi command mode is themeyellow on themeblack, and the
# prompt in insert mode is themeblack on themeyellow.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX2 capture-pane -p -e -t0 | cat -v
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}
last() { $TMUX2 capture-pane -p -e -t0 | tail -n 1; }

$TMUX new -d -x70 -y10 -s main cat || exit 1
$TMUX set -g status-keys vi || exit 1
$TMUX set -s theme dark || exit 1
$TMUX set -s dark-theme-black '#101010' || exit 1
$TMUX set -s dark-theme-yellow '#aaaa00' || exit 1
$TMUX2 new -d -x70 -y10 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

$TMUX2 send-keys C-b :
sleep 1
# Insert mode: message-style, black on yellow.
last | grep -q '38;2;16;16;16m' || fail "insert mode: no black text"
last | grep -q '48;2;170;170;0m' || fail "insert mode: no yellow background"
$TMUX2 send-keys Escape
sleep 1
# Command mode: message-command-style, yellow on black.
last | grep -q '38;2;170;170;0m' || fail "command mode: no yellow text"
last | grep -q '48;2;16;16;16m' || fail "command mode: no black background"
last | grep -q '48;2;170;170;0m' && fail "command mode: still a yellow background"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
