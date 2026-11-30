#!/bin/sh

# select-pane -L/-R/-U/-D find the pane next to the current one also when the
# scrollbars take space between the panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# The index of the active pane after the commands.
active() { $TMUX "$@" || exit 1; $TMUX display -p '#{pane_index}'; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -wg pane-scrollbars on || exit 1

# Panes 0 | 1 and 2 below pane 1.
$TMUX splitw -h cat || exit 1
$TMUX splitw -t:.1 -v cat || exit 1

for pos in left right; do
	$TMUX set -wg pane-scrollbars-position $pos || exit 1
	$TMUX selectp -t:.2 || exit 1
	[ "$(active selectp -U)" = 1 ] || fail "$pos: up from 2"
	[ "$(active selectp -D)" = 2 ] || fail "$pos: down from 1"
	[ "$(active selectp -L)" = 0 ] || fail "$pos: left from 2"
	[ "$(active selectp -R)" != 0 ] || fail "$pos: right from 0"
	$TMUX selectp -t:.1 || exit 1
	[ "$(active selectp -L)" = 0 ] || fail "$pos: left from 1"
	[ "$(active selectp -R)" = 1 ] || fail "$pos: right from 0 to 1"
done

$TMUX kill-server 2>/dev/null
exit 0
