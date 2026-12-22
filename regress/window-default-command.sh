#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 has no window-default-command option.

PATH=/bin:/usr/bin
TERM=screen
LANG=C.UTF-8

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
. ./regress-common.inc
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

start_command()
{
	$TMUX display-message -p -t "$1" '#{pane_start_command}'
}

$TMUX -f/dev/null new-session -d -sfoo || exit 1
$TMUX set -g default-command 'sleep 100' || exit 1

$TMUX set -w -t foo:0 window-default-command 'sleep 200' || exit 1
$TMUX split-window -d -t foo:0 || exit 1
v=$(start_command foo:0.1)
[ "$v" = '"sleep 200"' ] || fail "window option not used: $v"

# Empty falls back to default-command.
$TMUX set -w -t foo:0 window-default-command '' || exit 1
$TMUX split-window -d -t foo:0 || exit 1
v=$(start_command foo:0.1)
[ "$v" = '"sleep 100"' ] || fail "no fallback: $v"

# A global value applies to new windows.
$TMUX set -gw window-default-command 'sleep 300' || exit 1
$TMUX new-window -d -t foo:1 || exit 1
v=$(start_command foo:1.0)
[ "$v" = '"sleep 300"' ] || fail "global window option not used: $v"

# A command given to the spawn command wins.
$TMUX new-window -d -t foo:2 'sleep 400' || exit 1
v=$(start_command foo:2.0)
[ "$v" = '"sleep 400"' ] || fail "explicit command not used: $v"

$TMUX kill-server 2>/dev/null
exit 0
