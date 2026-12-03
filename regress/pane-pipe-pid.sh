#!/bin/sh

# pane_pipe_pid is the process of pipe-pane (empty without a pipe). It leads
# its own process group, so it and its children can be killed together.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 || exit 1
[ -z "$($TMUX display -p '#{pane_pipe_pid}')" ] || exit 1

$TMUX pipe-pane -o 'sleep 100' || exit 1
pid=$($TMUX display -p '#{pane_pipe_pid}')
case "$pid" in
'' | *[!0-9]*) echo "pid: $pid"; exit 1 ;;
esac
pgid=$(ps -o pgid= -p "$pid" | tr -d ' ')
[ "$pgid" = "$pid" ] || { echo "pid $pid pgid $pgid"; exit 1; }

$TMUX pipe-pane || exit 1
[ -z "$($TMUX display -p '#{pane_pipe_pid}')" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
