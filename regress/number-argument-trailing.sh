#!/bin/sh
# Fails on tmux 3.8 on purpose: it accepts text after these numbers.

# A number in a key name, in a subscription and in a client flag takes all of
# its text.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestB$$ -f/dev/null"
trap '$TMUX kill-server 2>/dev/null; $OUTER kill-server 2>/dev/null' EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_flags()
{
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX list-clients -F '#{client_flags}')
		case ",$got," in
		*,"$1",*) return 0 ;;
		esac
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

$TMUX new-session -d -x80 -y24 cat || exit 1

$TMUX bind-key -n User5 display-message || fail "User5 refused"
$TMUX bind-key -n User5x display-message 2>/dev/null &&
	fail "User5x accepted"

$TMUX set-hook -B '@n:%0:#{pane_id}' 'display-message' ||
	fail "pane subscription refused"
$TMUX set-hook -B '@n:%0x:#{pane_id}' 'display-message' 2>/dev/null &&
	fail "pane %0x accepted"
$TMUX set-hook -B '@n:@0x:#{window_id}' 'display-message' 2>/dev/null &&
	fail "window @0x accepted"

$OUTER new-session -d -x80 -y24 "$TMUX -C attach" || exit 1
wait_flags control-mode || fail "no control client"
client=$($TMUX list-clients -F '#{client_name}')
$TMUX refresh-client -t "$client" -f pause-after=5x
$TMUX refresh-client -t "$client" -f no-output
wait_flags no-output || fail "no-output not set: $got"
case $got in *pause-after*) fail "pause-after=5x accepted: $got" ;; esac
$TMUX refresh-client -t "$client" -f pause-after=5
wait_flags pause-after=5 || fail "pause-after=5 not set: $got"

exit 0
