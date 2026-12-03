#!/bin/sh

# swap-window has an after hook (tmux 5269e14113 "Add after-swap-window hook"):
# after-swap-window is a hook option and it runs after the command.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s one 'sleep 100' || exit 1
$TMUX neww -d -n second 'sleep 100' || exit 1

$TMUX set-hook -g after-swap-window 'set -g @swapped "#{hook_arguments}"' ||
	fail "set-hook after-swap-window"
case "$($TMUX show-hooks -g after-swap-window)" in
after-swap-window*) ;;
*) fail "show-hooks: $($TMUX show-hooks -g after-swap-window)" ;;
esac

[ "$($TMUX display -p '#{window_name}')" != second ] || fail "wrong start window"
$TMUX swap-window -d -s :0 -t :1 || fail "swap-window"

i=0
while [ $i -lt 30 ]; do
	[ -n "$($TMUX show -gv @swapped 2>/dev/null)" ] && break
	i=$((i + 1))
	sleep 0.1
done
[ -n "$($TMUX show -gv @swapped 2>/dev/null)" ] || fail "after-swap-window did not run"
[ "$($TMUX display -p -t :0 '#{window_name}')" = second ] || fail "the windows were not swapped"

$TMUX kill-server 2>/dev/null
exit 0
