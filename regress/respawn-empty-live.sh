#!/bin/sh

# respawn-pane -E -k and respawn-window -E -k of a pane with a running process
# keep the pane: when the old process has gone, the pane is still there, empty,
# and can be respawned with a command again. Fails on tmux 3.8 on purpose: C
# keeps the pid of the old process, so the empty pane is destroyed when that
# process exits (a kept difference).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 0.3

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

pid() { $TMUX display -p -t "$1" '#{pane_pid}'; }
panes() { $TMUX list-panes -a | wc -l; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-window -d 'sleep 100' || exit 1
[ "$(panes)" -eq 2 ] || fail "start: $(panes)"

p=$(pid %0)
$TMUX respawn-pane -E -k -t %0 || fail "respawn-pane -E -k"
sleep 1
! kill -0 "$p" 2>/dev/null || fail "process $p still running"
[ "$(panes)" -eq 2 ] || fail "panes after the process has gone: $(panes)"
$TMUX respawn-pane -t %0 'sleep 100' || fail "respawn-pane of an empty pane"
[ -n "$(pid %0)" ] && [ "$(pid %0)" != "$p" ] || fail "respawn-pane after -E: pid '$(pid %0)'"

# The same with respawn-window.
p=$(pid %1)
$TMUX respawn-window -E -k -t :1 || fail "respawn-window -E -k"
sleep 1
! kill -0 "$p" 2>/dev/null || fail "window process $p still running"
[ "$(panes)" -eq 2 ] || fail "panes after the process has gone: $(panes)"

$TMUX display-message -p ok >/dev/null || fail "server stopped"
$TMUX kill-server 2>/dev/null
exit 0
