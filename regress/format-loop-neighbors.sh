#!/bin/sh

# In a W: loop the format has window_after_active and window_before_active
# and, for the neighbours, next_window_index, next_window_active,
# prev_window_index, prev_window_active and next_@name / prev_@name for
# window user options. window-status-separator is expanded.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y10 || exit 1
$TMUX neww -d || exit 1
$TMUX neww -d || exit 1
$TMUX select-window -t:1 || exit 1
$TMUX set -w -t:0 @mark zero || exit 1
$TMUX set -w -t:2 @mark two || exit 1

got=$($TMUX display -p '#{W:[#{window_index} a=#{window_after_active} b=#{window_before_active} n=#{next_window_index}/#{next_window_active}/#{next_@mark} p=#{prev_window_index}/#{prev_window_active}/#{prev_@mark}]}')
want='[0 a=0 b=1 n=1/1/ p=//][1 a=0 b=0 n=2/0/two p=0/0/zero][2 a=1 b=0 n=// p=1/1/]'
[ "$got" = "$want" ] || { echo "$got"; echo "$want"; exit 1; }

$TMUX set -g window-status-separator '|#{window_index}|' || exit 1
got=$($TMUX display -p '#{E:status-format[0]}')
case "$got" in
*'|0|'*) ;;
*) echo "$got"; exit 1 ;;
esac

$TMUX kill-server 2>/dev/null
exit 0
