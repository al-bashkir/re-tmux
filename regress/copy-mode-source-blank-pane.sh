#!/bin/sh

# copy-mode -s from a blank pane trims the copy to zero lines; it must
# keep at least one (as upstream master does).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s test -x20 -y5 'printf "\033[H\033[2J"; cat' || exit 1
$TMUX neww -d -t test:1 cat || exit 1
sleep 1
$TMUX copy-mode -s test:0.0 -t test:1.0 || exit 1
$TMUX has || exit 1
[ "$($TMUX display -p -t test:1.0 '#{pane_in_mode}')" = 1 ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
