#!/bin/sh

. ./regress-common.inc

# The formats of a client: its size, terminal, flags, key table, prefix and
# times, for a client of a terminal, for a read-only client and for a control
# client. The values come from tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# wait_clients N: wait until the server has N clients.
wait_clients() {
	n=0
	while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne "$1" ]; do
		[ $n -lt 200 ] || fail "the server does not have $1 clients"
		sleep 0.05
		n=$((n + 1))
	done
}

# want NAME EXPECTED FORMAT [TARGET]: check a format of a client.
want() {
	got=$($TMUX display -p ${4:+-c "$4"} "$3")
	[ "$got" = "$2" ] || fail "$1: '$got', expected '$2'"
}

$TMUX new -d -x40 -y10 -s main || exit 1
$TMUX2 new -d -x60 -y12 "env TERM=xterm-256color $TMUX attach" || exit 1
wait_clients 1
c=$($TMUX list-clients -F '#{client_name}')
[ -n "$c" ] || fail "no client name"

want session main '#{client_session}' "$c"
case $($TMUX display -p -c "$c" '#{client_utf8}') in
0 | 1) ;;
*) fail "utf8: '$($TMUX display -p -c "$c" '#{client_utf8}')'" ;;
esac
want readonly 0 '#{client_readonly}' "$c"
want control_mode 0 '#{client_control_mode}' "$c"
want width 60 '#{client_width}' "$c"
want termname xterm-256color '#{client_termname}' "$c"
want tty "$($TMUX2 display -p -t 0 '#{pane_tty}')" '#{client_tty}' "$c"
case $($TMUX display -p -c "$c" '#{client_colours}') in
2 | 8 | 16 | 256 | 16777216) ;;
*) fail "colours: '$($TMUX display -p -c "$c" '#{client_colours}')'" ;;
esac
want discarded 0 '#{client_discarded}' "$c"
case $($TMUX display -p -c "$c" '#{client_flags}') in
*attached*) ;;
*) fail "flags: '$($TMUX display -p -c "$c" '#{client_flags}')' has no attached" ;;
esac
for f in client_activity client_created client_written client_cell_width client_cell_height client_height; do
	v=$($TMUX display -p -c "$c" "#{$f}")
	case $v in
	'' | *[!0-9]*) fail "$f: '$v'" ;;
	esac
done
[ "$($TMUX display -p -c "$c" '#{client_created}')" -gt 0 ] || fail "client_created is 0"
[ "$($TMUX display -p -c "$c" '#{client_height}')" -gt 0 ] || fail "client_height is 0"

# The key table and the prefix flag.
want key_table root '#{client_key_table}' "$c"
want prefix 0 '#{client_prefix}' "$c"
$TMUX switch-client -c "$c" -T prefix || fail "switch-client -T prefix"
want key_table prefix '#{client_key_table}' "$c"
want prefix 1 '#{client_prefix}' "$c"
$TMUX switch-client -c "$c" -T root || fail "switch-client -T root"
want prefix 0 '#{client_prefix}' "$c"

stop_server $TMUX2
stop_server $TMUX

# A read-only client.
$TMUX new -d -x40 -y10 -s main || exit 1
$TMUX2 new -d -x60 -y12 "env TERM=screen $TMUX attach -r" || exit 1
wait_clients 1
c=$($TMUX list-clients -F '#{client_name}')
want readonly 1 '#{client_readonly}' "$c"
want termname screen '#{client_termname}' "$c"
case $($TMUX display -p -c "$c" '#{client_flags}') in
*read-only*) ;;
*) fail "flags: '$($TMUX display -p -c "$c" '#{client_flags}')' has no read-only" ;;
esac
stop_server $TMUX2
stop_server $TMUX

# A control client.
$TMUX new -d -x40 -y10 -s main || exit 1
$TMUX2 new -d -x60 -y12 "env TERM=screen $TMUX -C attach" || exit 1
wait_clients 1
c=$($TMUX list-clients -F '#{client_name}')
want control_mode 1 '#{client_control_mode}' "$c"
case $($TMUX display -p -c "$c" '#{client_flags}') in
*control-mode*) ;;
*) fail "flags: '$($TMUX display -p -c "$c" '#{client_flags}')' has no control-mode" ;;
esac

stop_server $TMUX2
stop_server $TMUX
exit 0
