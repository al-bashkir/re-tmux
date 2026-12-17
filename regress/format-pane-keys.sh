#!/bin/sh

. ./regress-common.inc

# The formats of a pane: id, index, place and size, the edges it touches, the
# flags (active, last, marked, zoomed, floating, input off), the process, the
# pipe, the end of the process, the times and the shell command marks.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# want NAME EXPECTED FORMAT TARGET: check a format of a pane.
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

$TMUX new -d -x41 -y11 -s main cat || exit 1
$TMUX set -g remain-on-exit on || exit 1
$TMUX split-window -d -h -t main:0.0 cat || exit 1
$TMUX split-window -d -v -t main:0.1 cat || exit 1

# The panes: %0 on the left, %1 at the top right, %2 at the bottom right.
want id '%0' '#{pane_id}' main:0.0
want id2 '%2' '#{pane_id}' main:0.2
want index 2 '#{pane_index}' main:0.2
want left 0 '#{pane_left}' main:0.0
want left1 21 '#{pane_left}' main:0.1
want x 21 '#{pane_x}' main:0.1
want top 0 '#{pane_top}' main:0.1
want top2 6 '#{pane_top}' main:0.2
want y 6 '#{pane_y}' main:0.2
want width 20 '#{pane_width}' main:0.0
want width1 20 '#{pane_width}' main:0.1
want height 11 '#{pane_height}' main:0.0
want height1 5 '#{pane_height}' main:0.1
want right 19 '#{pane_right}' main:0.0
want right1 40 '#{pane_right}' main:0.1
want bottom 10 '#{pane_bottom}' main:0.0
want bottom1 4 '#{pane_bottom}' main:0.1
want at_left 1 '#{pane_at_left}' main:0.0
want at_left1 0 '#{pane_at_left}' main:0.1
want at_right 0 '#{pane_at_right}' main:0.0
want at_right1 1 '#{pane_at_right}' main:0.1
want at_top 1 '#{pane_at_top}' main:0.1
want at_top2 0 '#{pane_at_top}' main:0.2
want at_bottom 0 '#{pane_at_bottom}' main:0.1
want at_bottom2 1 '#{pane_at_bottom}' main:0.2
want at_bottom0 1 '#{pane_at_bottom}' main:0.0
want z 1 '#{pane_z}' main:0.0
want active 1 '#{pane_active}' main:0.0
want active2 0 '#{pane_active}' main:0.2
want input_off 0 '#{pane_input_off}' main:0.0
want unseen 0 '#{pane_unseen_changes}' main:0.0
want zoomed 0 '#{pane_zoomed_flag}' main:0.0
want floating 0 '#{pane_floating_flag}' main:0.0
want modal 0 '#{pane_modal_flag}' main:0.0
want marked 0 '#{pane_marked}' main:0.0
want marked_set 0 '#{pane_marked_set}' main:0.0
want dead 0 '#{pane_dead}' main:0.0
want dead_status '' '#{pane_dead_status}' main:0.0
want dead_signal '' '#{pane_dead_signal}' main:0.0
want dead_time '' '#{pane_dead_time}' main:0.0
want pipe 0 '#{pane_pipe}' main:0.0
want pipe_pid '' '#{pane_pipe_pid}' main:0.0
want unzoomed_width 20 '#{pane_unzoomed_width}' main:0.0
want unzoomed_height 11 '#{pane_unzoomed_height}' main:0.0
want scroll_lower 10 '#{scroll_region_lower}' main:0.0
want scroll_upper 0 '#{scroll_region_upper}' main:0.0
case $($TMUX display -p -t main:0.0 '#{pane_pid}') in
'' | *[!0-9]*) fail "pane_pid: '$($TMUX display -p -t main:0.0 '#{pane_pid}')'" ;;
esac
want command_running 0 '#{pane_command_running}' main:0.0
want command_status '' '#{pane_command_status}' main:0.0
want command_duration '' '#{pane_command_duration}' main:0.0

# The last pane and the mark.
$TMUX select-pane -t main:0.2 || exit 1
$TMUX select-pane -t main:0.0 || exit 1
want last 1 '#{pane_last}' main:0.2
want last0 0 '#{pane_last}' main:0.1
want active0 1 '#{pane_active}' main:0.0
$TMUX select-pane -m -t main:0.1 || exit 1
want marked 1 '#{pane_marked}' main:0.1
want marked_other 0 '#{pane_marked}' main:0.0
want marked_set 1 '#{pane_marked_set}' main:0.0
$TMUX select-pane -M || exit 1

# Input off.
$TMUX select-pane -d -t main:0.0 || exit 1
want input_off 1 '#{pane_input_off}' main:0.0
$TMUX select-pane -e -t main:0.0 || exit 1

# The zoom: the unzoomed size stays.
$TMUX resize-pane -Z -t main:0.1 || exit 1
want zoomed 1 '#{pane_zoomed_flag}' main:0.1
want width_zoomed 41 '#{pane_width}' main:0.1
want unzoomed_width 20 '#{pane_unzoomed_width}' main:0.1
want unzoomed_height 5 '#{pane_unzoomed_height}' main:0.1
$TMUX resize-pane -Z -t main:0.1 || exit 1

# A floating pane.
$TMUX new-pane -d -x 10 -y 4 cat || exit 1
want floating 1 '#{pane_floating_flag}' main:0.3
want floating0 0 '#{pane_floating_flag}' main:0.0

# A pipe.
$TMUX pipe-pane -t main:0.0 'cat >/dev/null' || exit 1
want pipe 1 '#{pane_pipe}' main:0.0
case $($TMUX display -p -t main:0.0 '#{pane_pipe_pid}') in
'' | *[!0-9]*) fail "pane_pipe_pid" ;;
esac
$TMUX pipe-pane -t main:0.0 || exit 1

# A pane that ends: with a status, and with a signal.
$TMUX new-window -d -t main:5 "exit 3" || exit 1
wait_for dead 1 '#{pane_dead}' main:5
want dead_status 3 '#{pane_dead_status}' main:5
want dead_signal '' '#{pane_dead_signal}' main:5
want pid '' '#{pane_pid}' main:5
$TMUX new-window -d -t main:6 "kill -9 \$\$" || exit 1
wait_for dead 1 '#{pane_dead}' main:6
want dead_signal 9 '#{pane_dead_signal}' main:6
want dead_status '' '#{pane_dead_status}' main:6
case $($TMUX display -p -t main:6 '#{pane_dead_time}') in
'' | *[!0-9]*) fail "pane_dead_time" ;;
esac

# The output time and the shell command marks.
$TMUX new-window -d -t main:7 "printf 'x\n'; cat" || exit 1
case $($TMUX display -p -t main:7 '#{pane_last_output_time}') in
*[!0-9]*) fail "pane_last_output_time" ;;
esac
$TMUX new-window -d -t main:8 "printf '\033]133;A\033\\\\\033]133;C\033\\\\'; cat" || exit 1
wait_for command_running 1 '#{pane_command_running}' main:8
case $($TMUX display -p -t main:8 '#{pane_command_start_time}') in
'' | *[!0-9]*) fail "pane_command_start_time" ;;
esac
want command_status '' '#{pane_command_status}' main:8
$TMUX new-window -d -t main:9 "printf '\033]133;C\033\\\\\033]133;D;5\033\\\\'; cat" || exit 1
wait_for command_status 5 '#{pane_command_status}' main:9
want command_running 0 '#{pane_command_running}' main:9
case $($TMUX display -p -t main:9 '#{pane_command_end_time}') in
'' | *[!0-9]*) fail "pane_command_end_time" ;;
esac
case $($TMUX display -p -t main:9 '#{pane_command_duration}') in
'' | *[!0-9]*) fail "pane_command_duration" ;;
esac

stop_server $TMUX
exit 0
