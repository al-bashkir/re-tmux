#!/bin/sh

# A hook for a pane (here pane-title-changed) has the window of the pane in
# hook_window and hook_window_name as well as hook_pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 -n first 'sleep 100' || exit 1
$TMUX new-window -d -n second 'sleep 100' || exit 1
$TMUX set -g allow-set-title on || exit 1
$TMUX set-hook -g pane-title-changed \
	'set -gF @h "#{hook_pane} #{hook_window} #{hook_window_name}"' || exit 1

# Change the title of the pane in the second window.
tty=$($TMUX display-message -p -t second '#{pane_tty}')
want="$($TMUX display-message -p -t second '#{pane_id} #{window_id} #{window_name}')"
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
