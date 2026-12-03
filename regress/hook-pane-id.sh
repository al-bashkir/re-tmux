#!/bin/sh

# The format hook_pane of a pane hook (here pane-title-changed) is the id of
# the pane, like %1 (one %).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g allow-set-title on || exit 1
$TMUX set-hook -g pane-title-changed 'set -gF @h "#{hook_pane}"' || exit 1

tty=$($TMUX display-message -p '#{pane_tty}')
want="$($TMUX display-message -p '#{pane_id}')"
printf '\033]2;newtitle\007' >"$tty"
i=0
while [ $i -lt 50 ]; do
	got=$($TMUX show -gv @h 2>/dev/null)
	[ "$got" = "$want" ] && break
	sleep 0.1
	i=$((i + 1))
done
[ "$got" = "$want" ] || fail "expected '$want' but got '$got'"

$TMUX kill-server 2>/dev/null
exit 0
