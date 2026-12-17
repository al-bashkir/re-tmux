#!/bin/sh

. ./regress-common.inc

# The formats of a window and of a winlink: id, index, name, size, panes,
# flags, links to other sessions, the windows that sessions and clients show,
# the stack of the last windows, the mark, zoom, manual size and layout.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# want NAME EXPECTED FORMAT TARGET: check a format of a window.
want() {
	got=$($TMUX display -p -t "$4" "$3")
	[ "$got" = "$2" ] || fail "$1: '$got', expected '$2'"
}

# wait_for NAME EXPECTED FORMAT TARGET: like want, but wait for the value.
wait_for() {
	n=0
	while [ "$($TMUX display -p -t "$4" "$3")" != "$2" ]; do
		[ $n -lt 100 ] || fail "$1: '$($TMUX display -p -t "$4" "$3")', expected '$2'"
		sleep 0.1
		n=$((n + 1))
	done
}

$TMUX new -d -x40 -y10 -s main -n first cat || exit 1
$TMUX new-window -d -t main:3 -n 'se cond' cat || exit 1
$TMUX new-window -d -t main:5 -n third cat || exit 1
$TMUX split-window -d -t main:3 cat || exit 1
$TMUX new -d -s other cat || exit 1

want id '@0' '#{window_id}' main:0
want id3 '@1' '#{window_id}' main:3
want index 3 '#{window_index}' main:3
want name 'se cond' '#{window_name}' main:3
want width 40 '#{window_width}' main:0
want height 10 '#{window_height}' main:0
for f in window_cell_width window_cell_height window_activity; do
	v=$($TMUX display -p -t main:0 "#{$f}")
	case $v in
	*[!0-9]*) fail "$f: '$v'" ;;
	esac
done
want panes 2 '#{window_panes}' main:3
want panes1 1 '#{window_panes}' main:0
want active 1 '#{window_active}' main:0
want active3 0 '#{window_active}' main:3
want flags '*' '#{window_flags}' main:0
want flags3 '' '#{window_flags}' main:3
want raw_flags '*' '#{window_raw_flags}' main:0
want start 1 '#{window_start_flag}' main:0
want start3 0 '#{window_start_flag}' main:3
want end 1 '#{window_end_flag}' main:5
want end3 0 '#{window_end_flag}' main:3
want last 0 '#{window_last_flag}' main:0
want linked 0 '#{window_linked}' main:0
want linked_sessions 1 '#{window_linked_sessions}' main:0
want linked_list main '#{window_linked_sessions_list}' main:0
want active_sessions 1 '#{window_active_sessions}' main:0
want active_sessions0 0 '#{window_active_sessions}' main:3
want active_sessions_list main '#{window_active_sessions_list}' main:0
want active_sessions_list3 '' '#{window_active_sessions_list}' main:3
want active_clients 0 '#{window_active_clients}' main:0
want active_clients_list '' '#{window_active_clients_list}' main:0
want activity_flag 0 '#{window_activity_flag}' main:3
want bell_flag 0 '#{window_bell_flag}' main:3
want silence_flag 0 '#{window_silence_flag}' main:3
want zoomed 0 '#{window_zoomed_flag}' main:3
want marked 0 '#{window_marked_flag}' main:3
want modal '' '#{window_modal_pane}' main:3
want agent_state '' '#{window_agent_state}' main:3
want manual_height '' '#{window_manual_height}' main:3
want manual_width '' '#{window_manual_width}' main:3
want format 0 '#{window_format}' main:3
want stack_index 0 '#{window_stack_index}' main:3
layout=$($TMUX display -p -t main:3 '#{window_layout}')
case $layout in
*40*10*) ;;
*) fail "window_layout: '$layout'" ;;
esac
want visible_layout "$layout" '#{window_visible_layout}' main:3

# The stack of the last windows.
$TMUX select-window -t main:3 || exit 1
$TMUX select-window -t main:5 || exit 1
want stack_index_3 1 '#{window_stack_index}' main:3
want stack_index_0 2 '#{window_stack_index}' main:0
want stack_index_5 0 '#{window_stack_index}' main:5
want last_flag 1 '#{window_last_flag}' main:3
want flags_last '-' '#{window_flags}' main:3
want flags_current '*' '#{window_flags}' main:5

# The mark and the zoom.
$TMUX select-pane -m -t main:3.0 || exit 1
want marked 1 '#{window_marked_flag}' main:3
want flags_marked '-M' '#{window_flags}' main:3
$TMUX select-pane -M || exit 1
$TMUX resize-pane -Z -t main:3.0 || exit 1
want zoomed 1 '#{window_zoomed_flag}' main:3
want flags_zoomed '-Z' '#{window_flags}' main:3
$TMUX resize-pane -Z -t main:3.0 || exit 1

# The manual size.
$TMUX set -w -t main:3 window-size manual || exit 1
$TMUX resize-window -t main:3 -x 30 -y 6 || exit 1
want manual_width 30 '#{window_manual_width}' main:3
want manual_height 6 '#{window_manual_height}' main:3
want manual_width_other '' '#{window_manual_width}' main:0

# A window in two sessions.
$TMUX link-window -s main:3 -t other:7 || exit 1
want linked 1 '#{window_linked}' main:3
want linked_sessions 2 '#{window_linked_sessions}' main:3
want linked_list 'main,other' '#{window_linked_sessions_list}' main:3
want linked_other 1 '#{window_linked}' other:7
want index_other 7 '#{window_index}' other:7
want active_sessions 1 '#{window_active_sessions}' other:7
want active_sessions_list other '#{window_active_sessions_list}' other:7
$TMUX select-window -t other:7 || exit 1
want active_sessions 1 '#{window_active_sessions}' main:3
want active_sessions 1 '#{window_active_sessions}' other:7
want active_sessions_list other '#{window_active_sessions_list}' other:7
$TMUX select-window -t main:3 || exit 1
want active_sessions 2 '#{window_active_sessions}' main:3
want active_sessions_list 'main,other' '#{window_active_sessions_list}' main:3

# A client shows a window.
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach -t main" || exit 1
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	[ $n -lt 200 ] || fail "no client"
	sleep 0.05
	n=$((n + 1))
done
c=$($TMUX list-clients -F '#{client_name}')
want active_clients 1 '#{window_active_clients}' main:3
want active_clients_list "$c" '#{window_active_clients_list}' main:3
want active_clients0 0 '#{window_active_clients}' main:0
want active_clients_list0 '' '#{window_active_clients_list}' main:0

# Alerts: output in a window that is not the current one.
$TMUX setw -g monitor-activity on || exit 1
$TMUX send-keys -t main:0 x Enter || exit 1
wait_for activity_flag 1 '#{window_activity_flag}' main:0
want flags_alert '##' '#{window_flags}' main:0
want raw_flags_alert '#' '#{window_raw_flags}' main:0

stop_server $TMUX2
stop_server $TMUX
exit 0
