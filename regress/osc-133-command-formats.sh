#!/bin/sh

. ./regress-common.inc

# OSC 133 from a program in a pane sets the formats pane_last_output_time
# (any output), pane_last_prompt_time (A), pane_command_start_time,
# pane_command_running and pane_command_duration (C), and
# pane_command_end_time, pane_command_status and pane_command_duration (D;N)
# (tmux f3c6b4f1a3). A malformed, empty, long or non-UTF-8 sequence changes
# nothing that matters and never stops the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# Set: running, status, start time, end time, prompt time, output time.
F='#{pane_command_running}|#{pane_command_status}|#{?pane_command_start_time,S,-}|#{?pane_command_end_time,E,-}|#{?pane_last_prompt_time,P,-}|#{?pane_last_output_time,O,-}'

# $1: name, $2: printf text, $3: wanted formats (unset: no check, only that the
# server answers).
run() {
	stop_server $TMUX
	sleep 0.2
	$TMUX new -d -x40 -y5 "printf '$2'; sleep 100" || fail "$1: new"
	sleep 0.5
	got=$($TMUX display -p "$F") || fail "$1: the server is gone"
	if [ -n "$3" ] && [ "$got" != "$3" ]; then
		fail "$1: '$got', not '$3'"
	fi
}

run nothing 'hi' '0||-|-|-|O'
run prompt '\033]133;A\007' '0||-|-|P|O'
run start '\033]133;C\007' '1||S|-|-|O'
run end-status '\033]133;C\007\033]133;D;7\007' '0|7|S|E|-|O'
run end-st '\033]133;C\033\\\033]133;D;3\033\\' '0|3|S|E|-|O'
run end-no-start '\033]133;D;3\007' '0|3|-|E|-|O'
run end-space '\033]133;C\007\033]133;D; 7\007' '0|7|S|E|-|O'
run end-plus '\033]133;C\007\033]133;D;+7\007' '0|7|S|E|-|O'
run restart '\033]133;C\007\033]133;D;5\007\033]133;C\007' '1||S|-|-|O'
run other-letter '\033]133;Z\007' '0||-|-|-|O'
run prompt-option '\033]133;A;k=s\007' '0||-|-|P|O'

# Sequences that are empty, malformed, very long or not UTF-8 do not stop the
# server. The result is the same one as with no sequence for these.
run empty '\033]133;\007' '0||-|-|-|O'
run no-number '\033]133\007' '0||-|-|-|O'
run long-a "\\033]133;A$(printf '%0900d' 0)\\007" '0||-|-|P|O'
run long-d "\\033]133;C\\007\\033]133;D;$(printf '%0900d' 7)\\007"
run bad-utf8 '\033]133;\377\377\007\033]133;A\207\007'
run bad-status '\033]133;C\007\033]133;D;\377\007'
run bad-status-2 '\033]133;C\007\033]133;D;7\377\007'
run letters '\033]133;C\007\033]133;D;7x\007'
run negative '\033]133;C\007\033]133;D;-1\007'
run huge '\033]133;C\007\033]133;D;99999999999999999999\007'
run over-int '\033]133;C\007\033]133;D;2147483648\007'
run no-semicolon '\033]133;C\007\033]133;D7\007'
run nbsp '\033]133;C\007\033]133;D;\302\2407\007'
run end-only-semicolon '\033]133;C\007\033]133;D;\007'

# The state of the command after the invalid status is the same as after an
# end with no status: finished, with an end time.
for n in letters negative huge over-int nbsp bad-status; do
	case $n in
	letters) seq='7x' ;;
	negative) seq='-1' ;;
	huge) seq='99999999999999999999' ;;
	over-int) seq='2147483648' ;;
	nbsp) seq='\302\2407' ;;
	bad-status) seq='\377' ;;
	esac
	run $n "\\033]133;C\\007\\033]133;D;$seq\\007"
	got=$($TMUX display -p '#{pane_command_running}|#{?pane_command_end_time,E,-}')
	[ "$got" = '0|E' ] || fail "$n: '$got', not '0|E'"
	# Only the white space of the C locale can come before the number.
	[ "$($TMUX display -p '#{pane_command_status}')" != 7 ] || fail "$n: status 7"
done

# A command that runs for a while: the duration of a finished command is the
# time between C and D, and it does not grow.
stop_server $TMUX
sleep 0.2
$TMUX new -d -x40 -y5 "printf '\\033]133;C\\007'; sleep 2; printf '\\033]133;D;0\\007'; sleep 100" || fail "duration: new"
sleep 0.5
[ "$($TMUX display -p '#{pane_command_running}')" = 1 ] || fail "duration: not running"
sleep 2.5
d=$($TMUX display -p '#{pane_command_running}|#{pane_command_status}|#{pane_command_duration}')
case $d in
0\|0\|2 | 0\|0\|3) ;;
*) fail "duration: '$d'" ;;
esac
sleep 1.5
[ "$($TMUX display -p '#{pane_command_duration}')" = "${d##*|}" ] || fail "duration grows"

# The times are plain times: the t modifier shows them.
[ -n "$($TMUX display -p '#{t:pane_command_start_time}')" ] || fail "t:pane_command_start_time"
[ -n "$($TMUX display -p '#{t:pane_last_output_time}')" ] || fail "t:pane_last_output_time"

# The formats are available for list-panes.
[ "$($TMUX list-panes -F '#{pane_command_status}')" = 0 ] || fail "list-panes"

$TMUX kill-server 2>/dev/null
exit 0
