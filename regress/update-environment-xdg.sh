#!/bin/sh

# XDG_CURRENT_DESKTOP, XDG_SESSION_DESKTOP and XDG_SESSION_TYPE are in the
# default update-environment, so a client that attaches updates them in the
# session environment.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 || exit 1
for name in XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP XDG_SESSION_TYPE; do
	$TMUX show -gv update-environment | grep -qx $name || fail "$name is not in update-environment"
done

$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color XDG_CURRENT_DESKTOP=a XDG_SESSION_DESKTOP=b XDG_SESSION_TYPE=wayland $TMUX attach" || exit 1
sleep 1
[ "$($TMUX show-environment XDG_SESSION_TYPE)" = "XDG_SESSION_TYPE=wayland" ] ||
	fail "environment: '$($TMUX show-environment XDG_SESSION_TYPE 2>&1)'"
[ "$($TMUX show-environment XDG_CURRENT_DESKTOP)" = "XDG_CURRENT_DESKTOP=a" ] ||
	fail "environment: '$($TMUX show-environment XDG_CURRENT_DESKTOP 2>&1)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
