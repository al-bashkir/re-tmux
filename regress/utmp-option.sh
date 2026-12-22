#!/bin/sh

# The server option utmp exists in a build with utempter. A change of it keeps
# the panes running, also with empty and dead panes. A build without utempter
# (and tmux 3.8) has no such option: there is nothing to check then.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new-session -d 'exec sleep 100' || exit 1
if ! v=$($TMUX show-options -sv utmp 2>&1); then
	[ "$v" = "invalid option: utmp" ] || fail "show utmp: $v"
	$TMUX kill-server 2>/dev/null
	exit 0
fi
[ "$v" = on ] || fail "default: $v"

$TMUX set-option -g remain-on-exit on || exit 1
$TMUX split-window -d 'exit 0' || exit 1
$TMUX split-window -d -E || exit 1
$TMUX set-option -s utmp off || exit 1
$TMUX set-option -s utmp on || exit 1
$TMUX respawn-pane -k -t .0 'exec sleep 100' || exit 1
$TMUX kill-pane -t .1 || exit 1
[ "$($TMUX display-message -p '#{window_panes}')" = 2 ] || fail "panes"

$TMUX kill-server 2>/dev/null
exit 0
