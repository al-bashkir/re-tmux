#!/bin/sh

. ./regress-common.inc

# The formats of the server and of the kind of a format: host, host_short,
# pid, uid, socket_path, server_sessions, next_session_id, start_time,
# session_format, window_format, pane_format and origin_flag.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 -s one || exit 1

host=$($TMUX display -p '#{host}')
[ "$host" = "$(uname -n)" ] || fail "host: '$host', expected '$(uname -n)'"
short=$($TMUX display -p '#{host_short}')
[ "$short" = "${host%%.*}" ] || fail "host_short: '$short', expected '${host%%.*}'"

pid=$($TMUX display -p '#{pid}')
case $pid in
'' | *[!0-9]*) fail "pid: '$pid'" ;;
esac
kill -0 "$pid" 2>/dev/null || fail "pid: '$pid' is not a process"

uid=$($TMUX display -p '#{uid}')
[ "$uid" = "$(id -u)" ] || fail "uid: '$uid', expected '$(id -u)'"

path=$($TMUX display -p '#{socket_path}')
[ -S "$path" ] || fail "socket_path: '$path' is not a socket"
[ "${path##*/}" = test ] || fail "socket_path: '$path' does not end with /test"

start=$($TMUX display -p '#{start_time}')
case $start in
'' | *[!0-9]*) fail "start_time: '$start'" ;;
esac
now=$(date +%s)
[ "$start" -gt 0 ] && [ "$start" -le "$now" ] || fail "start_time: '$start', now $now"

[ "$($TMUX display -p '#{server_sessions}')" = 1 ] ||
	fail "server_sessions: '$($TMUX display -p '#{server_sessions}')'"
next=$($TMUX display -p '#{next_session_id}')
made=$($TMUX new -d -P -F '#{session_id}' -s two) || fail "new-session two"
[ "$next" = "$made" ] || fail "next_session_id: '$next', the new session has '$made'"
[ "$($TMUX display -p '#{server_sessions}')" = 2 ] ||
	fail "server_sessions: '$($TMUX display -p '#{server_sessions}')', expected 2"

got=$($TMUX display -p '#{session_format}#{window_format}#{pane_format}')
[ "$got" = 001 ] || fail "display-message: '$got', expected '001'"
got=$($TMUX list-sessions -F '#{session_format}#{window_format}#{pane_format}' -f '#{==:#{session_name},one}')
[ "$got" = 100 ] || fail "list-sessions: '$got', expected '100'"
got=$($TMUX list-windows -t one -F '#{session_format}#{window_format}#{pane_format}')
[ "$got" = 010 ] || fail "list-windows: '$got', expected '010'"
got=$($TMUX list-panes -t one -F '#{session_format}#{window_format}#{pane_format}')
[ "$got" = 001 ] || fail "list-panes: '$got', expected '001'"

$TMUX new-window -d -t one -n origin "printf '\\033[?6h'; sleep 60" || fail "new-window"
n=0
while [ "$($TMUX display -p -t one:origin '#{origin_flag}')" != 1 ]; do
	[ $n -lt 100 ] || fail "origin_flag is not 1 after the program set it"
	sleep 0.05
	n=$((n + 1))
done
[ "$($TMUX display -p -t one:origin '#{origin_flag}')" = 1 ] ||
	fail "origin_flag of the window: '$($TMUX display -p -t one:origin '#{origin_flag}')'"
[ "$($TMUX display -p -t one:^ '#{origin_flag}')" = 0 ] ||
	fail "origin_flag of the other window: '$($TMUX display -p -t one:^ '#{origin_flag}')'"

stop_server $TMUX
exit 0
