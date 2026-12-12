#!/bin/sh

# The fields of an attached client in formats: the name of the terminal, the
# flags, the key table (with #{client_prefix} that compares it to the default
# one), the user and the user ID of the peer, and the row of a click on the
# status line (#{mouse_y}), at the bottom and at the top with two lines.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x81 -y21 "cat" || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
until [ -n "$($TMUX list-clients 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the client did not attach"
	sleep 0.1
done
n=0
until [ "$($TMUX2 display-message -p '#{mouse_any_flag}')" = 1 ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the client did not turn the mouse on"
	sleep 0.1
done

# check NAME EXPECTED FORMAT: the format has the value for the client.
check()
{
	got=$($TMUX display-message -p "$3")
	[ "$got" = "$2" ] || fail "$1: '$got', expected '$2'"
}

UID_=$(id -u)
USER_=$(id -un)
check "terminal" "xterm-256color" '#{client_termname}'
check "peer" "$UID_:$USER_" '#{client_uid}:#{client_user}'
check "tty and name" "1" '#{==:#{client_tty},#{client_name}}'
check "key table" "root:0" '#{client_key_table}:#{client_prefix}'
$TMUX switch-client -T prefix || fail "switch-client prefix failed"
check "prefix table" "prefix:1" '#{client_key_table}:#{client_prefix}'
$TMUX bind -T other x display-message x || fail "bind other failed"
$TMUX switch-client -T other || fail "switch-client other failed"
check "other table" "other:1" '#{client_key_table}:#{client_prefix}'
$TMUX switch-client -T root || fail "switch-client root failed"
check "flags" "attached,focused,UTF-8" '#{client_flags}'

# Click at column $1, row $2 (from 1), as an SGR sequence, to the client that
# runs in the outer server; then wait for the binding to set @r.
click()
{
	$TMUX set -gu @r
	# A click soon after another one is a double click.
	sleep 1
	$TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"
	i=0
	while [ $i -lt 50 ]; do
		[ -n "$($TMUX show -gqv @r)" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "no click at $1,$2"
}
want() { [ "$($TMUX show -gqv @r)" = "$1" ] || fail "$2: '$($TMUX show -gqv @r)', expected '$1'"; }

$TMUX bind -n MouseDown1StatusLeft set -gF @r 'left:#{mouse_x}:#{mouse_y}' || fail "bind failed"
$TMUX bind -n MouseDown1StatusDefault set -gF @r 'status:#{mouse_x}:#{mouse_y}' || fail "bind failed"

# The status line at the bottom is the last row of the client.
click 2 21
want "left:1:0" "status at the bottom"

# Two lines at the top: the second line is row 2 of the status, it has no left part.
$TMUX set -g status-position top || exit 1
$TMUX set -g status 2 || exit 1
n=0
until [ "$($TMUX2 capture-pane -p | head -n 1 | cut -c 1-3)" = "[0]" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the status line did not move to the top"
	sleep 0.1
done
n=0
until [ "$($TMUX display-message -p '#{window_height}')" = 19 ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the window did not shrink by two lines"
	sleep 0.1
done
click 2 1
want "left:1:0" "status at the top, first line"
click 30 2
want "status:29:1" "status at the top, second line"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
