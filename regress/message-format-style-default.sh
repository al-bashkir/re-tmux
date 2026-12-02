#!/bin/sh

# A message-format with no style of its own is drawn in message-style.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX set -g message-style 'bg=red' || exit 1
$TMUX set -g message-format '<#{message}>' || exit 1
$TMUX display-message -d 0 hello || exit 1
sleep 1
$TMUX2 capture-pane -pe -t 0 | tail -1 | grep -q '41m<hello>' ||
	fail "message-format without style: $($TMUX2 capture-pane -pe -t 0 | tail -1 | od -c | head -5)"

# A style in the format wins.
$TMUX set -g message-format '#[bg=blue]<#{message}>' || exit 1
$TMUX display-message -d 0 hello || exit 1
sleep 1
$TMUX2 capture-pane -pe -t 0 | tail -1 | grep -q '44m<hello>' ||
	fail "message-format with style"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
