#!/bin/sh

# new-session -A -c on an existing session sets its working directory.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s foo -c /tmp || exit 1
# There is no terminal to attach to; the directory is set before that.
$TMUX new -A -d -s foo -c /usr >/dev/null 2>&1
[ "$($TMUX display -p -t foo '#{session_path}')" = /usr ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
