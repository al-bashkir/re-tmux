#!/bin/sh

. ./regress-common.inc

# The formats of a session: id, name, path, windows, alerts, window stack,
# groups, attached clients, marked, times and window indexes, also for a
# session that is in no group and has no alert.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# want NAME EXPECTED FORMAT TARGET: check a format of a session.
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

$TMUX new -d -x40 -y10 -s main -c /tmp cat || exit 1
$TMUX new-window -d -t main:5 cat || exit 1
$TMUX new-window -d -t main:7 cat || exit 1
$TMUX new -d -s alone cat || exit 1
$TMUX set -g monitor-activity on || exit 1
$TMUX setw -g monitor-activity on || exit 1

want id '$0' '#{session_id}' main
want id1 '$1' '#{session_id}' alone
want name main '#{session_name}' main
want path /tmp '#{session_path}' main
want windows 3 '#{session_windows}' main
want windows1 1 '#{session_windows}' alone
want first 0 '#{active_window_index}' main
want last 7 '#{last_window_index}' main
want last1 0 '#{last_window_index}' alone
want grouped 0 '#{session_grouped}' main
want group '' '#{session_group}' main
want group_size '' '#{session_group_size}' main
want group_list '' '#{session_group_list}' main
want attached 0 '#{session_attached}' main
want many_attached 0 '#{session_many_attached}' main
want marked 0 '#{session_marked}' main
want alert '' '#{session_alert}' main
want alerts '' '#{session_alerts}' main
want activity_flag 0 '#{session_activity_flag}' main
want bell_flag 0 '#{session_bell_flag}' main
want silence_flag 0 '#{session_silence_flag}' main
want stack 0 '#{session_stack}' main
want attached_list '' '#{session_attached_list}' main
for f in session_created session_activity; do
	v=$($TMUX display -p -t main "#{$f}")
	case $v in
	'' | *[!0-9]*) fail "$f: '$v'" ;;
	esac
	[ "$v" -gt 0 ] || fail "$f is 0"
done
want last_attached '' '#{session_last_attached}' main

# The window stack: the current window, then the last windows.
$TMUX select-window -t main:5 || exit 1
$TMUX select-window -t main:7 || exit 1
$TMUX select-window -t main:0 || exit 1
want stack '0,7,5' '#{session_stack}' main
want active 0 '#{active_window_index}' main

# The mark.
$TMUX select-pane -m -t main:0 || exit 1
want marked 1 '#{session_marked}' main
want marked_other 0 '#{session_marked}' alone
$TMUX select-pane -M || exit 1
want marked 0 '#{session_marked}' main

# A session group.
$TMUX new -d -t main -s grp || exit 1
want grouped 1 '#{session_grouped}' main
want group main '#{session_group}' main
want group_size 2 '#{session_group_size}' main
want group_list 'main,grp' '#{session_group_list}' main
want group_list_grp 'main,grp' '#{session_group_list}' grp
want group_attached 0 '#{session_group_attached}' main
want group_many 0 '#{session_group_many_attached}' main
want group_attached_list '' '#{session_group_attached_list}' main
want grouped_alone 0 '#{session_grouped}' alone

# A client.
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach -t main" || exit 1
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	[ $n -lt 200 ] || fail "no client"
	sleep 0.05
	n=$((n + 1))
done
c=$($TMUX list-clients -F '#{client_name}')
want attached 1 '#{session_attached}' main
want many_attached 0 '#{session_many_attached}' main
want attached_list "$c" '#{session_attached_list}' main
want group_attached 1 '#{session_group_attached}' main
want group_attached_grp 1 '#{session_group_attached}' grp
want group_many 0 '#{session_group_many_attached}' main
want group_attached_list "$c" '#{session_group_attached_list}' main
want group_attached_list_grp "$c" '#{session_group_attached_list}' grp
[ "$($TMUX display -p -c "$c" -t main '#{session_active}')" = 1 ] || fail "session_active main"
[ "$($TMUX display -p -c "$c" -t alone '#{session_active}')" = 0 ] || fail "session_active alone"
[ "$($TMUX display -p -c "$c" -t grp '#{session_active}')" = 0 ] || fail "session_active grp"
want last_attached_set 1 '#{?#{>:#{session_last_attached},0},1,0}' main

$TMUX2 new -d -x40 -y10 -s two "env TERM=xterm-256color $TMUX attach -t main" 2>/dev/null
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 2 ]; do
	[ $n -lt 200 ] || fail "no second client"
	sleep 0.05
	n=$((n + 1))
done
want many_attached 1 '#{session_many_attached}' main
want attached 2 '#{session_attached}' main
want group_many 1 '#{session_group_many_attached}' main

# Alerts: output in a window that is not the current one is an activity alert.
$TMUX send-keys -t main:5 x Enter || exit 1
wait_for alert '#' '#{session_alert}' main
want activity_flag 1 '#{session_activity_flag}' main
wait_for alerts '5#,7#' '#{session_alerts}' main
$TMUX send-keys -t main:7 x Enter || exit 1
wait_for alerts '5#,7#' '#{session_alerts}' main
want alert '#' '#{session_alert}' main
want alert_alone '' '#{session_alert}' alone

stop_server $TMUX2
stop_server $TMUX
exit 0
