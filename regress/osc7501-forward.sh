#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 ignores OSC 7501.

# A client gives its terminal the program status of the active pane. The outer
# server is the terminal of the inner client here, so it has the status of the
# inner active pane.

. ./regress-common.inc
PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export TERM LC_ALL
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"
FORMAT='#{pane_program_state}|#{pane_program_kind}|#{pane_program_name}|#{pane_program_message}'

cleanup()
{
	result=$?
	trap - 0 1 15
	stop_server $TMUX2 || result=1
	stop_server $TMUX || result=1
	exit "$result"
}
trap cleanup 0 1 15

outer()
{
	wait_for_output "$1" $TMUX2 display-message -p -t outer: "$FORMAT" || {
		echo "expected <$1>"
		exit 1
	}
}
emit()
{
	$TMUX send-keys -t "$1" -l "printf '\033]7501;$2\007'" || exit 1
	$TMUX send-keys -t "$1" Enter || exit 1
}

$TMUX new-session -d -s inner -x 80 -y 24 /bin/sh || exit 1
$TMUX set-option -g status off || exit 1
first=$($TMUX display-message -p -t inner: '#{pane_id}')
$TMUX2 new-session -d -s outer -x 80 -y 24 \
    "$TEST_TMUX -LtestA$$ -f/dev/null attach-session -t inner" || exit 1
wait_for_clients 1 $TMUX || exit 1
wait_for_output 1 $TMUX display-message -p \
    '#{m:*programstatus*,#{client_termfeatures}}' || exit 1

emit "$first" 'state=blocked:kind=auth:app=clnkr:msg=aGVsbG8='
outer 'blocked|auth|clnkr|hello'

# A pane without a status takes it away, the first pane brings it back.
$TMUX split-window -t inner: /bin/sh || exit 1
outer '|||'
$TMUX select-pane -t "$first" || exit 1
outer 'blocked|auth|clnkr|hello'

emit "$first" 'state=clear'
outer '|||'
emit "$first" 'state=done'
outer 'done|||'

# The status goes when the client detaches.
$TMUX2 set-option -w -t outer: remain-on-exit on || exit 1
$TMUX detach-client -s inner || exit 1
wait_for_output 1 $TMUX2 display-message -p -t outer: '#{pane_dead}' || exit 1
# done stays when a pane dies, so only the clear from the client removes it.
outer '|||'
exit 0
