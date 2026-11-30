#!/bin/sh

# A hyperlink written in a popup is still sent to the terminal when the popup
# is drawn again (the popup is drawn from a copy of its screen).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u -T hyperlinks attach" || exit 1
$TMUX2 set -g -a terminal-features 'xterm*:hyperlinks' || exit 1
sleep 1

# The command waits for the popup to close.
$TMUX display-popup -E -w20 -h5 "printf '\033]8;;http://example.com\033\\\\link\033]8;;\033\\\\'; sleep 100" &
sleep 2
# Draw everything again.
$TMUX refresh-client || exit 1
sleep 1
$TMUX2 capture-pane -p -e -t 0 | grep -q 'http://example.com' || {
	$TMUX2 capture-pane -p -e -t 0 | od -c | head -20
	exit 1
}

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
