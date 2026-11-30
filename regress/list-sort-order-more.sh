#!/bin/sh

# list-windows sorts by creation (the oldest first) and size, list-panes sorts
# by size, name (the pane title) and index; -r reverses.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check expected command...: the command prints one item per line.
check() {
	want=$1; shift
	got=$("$@" | tr '\n' ' ')
	[ "$got" = "$want " ] || fail "$*: got '$got', want '$want'"
}

# The windows zc, yb, xa are created in this order, with names in the other
# order. ww is in a smaller session, and the last.
$TMUX new -d -s a -x80 -y24 -n zc cat || exit 1
sleep 0.1
$TMUX new-window -d -t a: -n yb cat || exit 1
sleep 0.1
$TMUX new-window -d -t a: -n xa cat || exit 1
sleep 0.1
$TMUX new -d -s b -x30 -y10 -n ww cat || exit 1

check 'a:zc a:yb a:xa b:ww' $TMUX lsw -a -O creation -F '#{session_name}:#{window_name}'
check 'b:ww a:xa a:yb a:zc' $TMUX lsw -a -O creation -r -F '#{session_name}:#{window_name}'
# The smallest first, the same size by name.
check 'b:ww a:xa a:yb a:zc' $TMUX lsw -a -O size -F '#{session_name}:#{window_name}'
check 'a:zc a:yb a:xa b:ww' $TMUX lsw -a -O size -r -F '#{session_name}:#{window_name}'

# Panes of a:zc: index order is 0 1 2, the sizes are 80x9, 80x8, 80x5, the
# titles zebra, apple, mango.
$TMUX split-window -d -t a:zc -l 5 cat || exit 1
$TMUX split-window -d -t a:zc cat || exit 1
$TMUX select-pane -t a:zc.0 -T zebra || exit 1
$TMUX select-pane -t a:zc.1 -T apple || exit 1
$TMUX select-pane -t a:zc.2 -T mango || exit 1
check '0 1 2' $TMUX lsp -t a:zc -F '#{pane_index}'
check '2 1 0' $TMUX lsp -t a:zc -O size -F '#{pane_index}'
check '0 1 2' $TMUX lsp -t a:zc -O size -r -F '#{pane_index}'
check '1 2 0' $TMUX lsp -t a:zc -O name -F '#{pane_index}'
check '0 2 1' $TMUX lsp -t a:zc -O name -r -F '#{pane_index}'
check '0 1 2' $TMUX lsp -t a:zc -O index -F '#{pane_index}'
check '2 1 0' $TMUX lsp -t a:zc -O index -r -F '#{pane_index}'

$TMUX kill-server 2>/dev/null
exit 0
