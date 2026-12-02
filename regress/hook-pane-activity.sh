#!/bin/sh

# pane-activity runs when there is new output in a pane, and not for a pane
# that is quiet.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
quiet=$($TMUX display -p '#{pane_id}')
busy=$($TMUX split-window -d -P -F '#{pane_id}' 'cat') || fail "split-window"
sleep 1

$TMUX set -g @pa none
$TMUX set-hook -g pane-activity \
    'set -gF @pa "#{?#{==:#{@pa},none},,#{@pa} }#{hook}:#{hook_pane}"' ||
    fail "set-hook"
sleep 1
[ "$($TMUX show -gv @pa)" = none ] || fail "hook ran for a quiet pane"

$TMUX send-keys -t "$busy" a || fail "send-keys"
i=0
while [ $i -lt 30 ]; do
	[ "$($TMUX show -gv @pa)" != none ] && break
	i=$((i + 1))
	sleep 0.2
done

got=$($TMUX show -gv @pa)
case "$got" in
"pane-activity:$busy"*) ;;
*) fail "no pane-activity for the busy pane: '$got'" ;;
esac
case "$got" in
*"$quiet"*) fail "pane-activity for the quiet pane: '$got'" ;;
esac

$TMUX kill-server 2>/dev/null
exit 0
