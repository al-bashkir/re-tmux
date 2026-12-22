#!/bin/sh
# Fails on tmux 3.8 on purpose: the DA reply did not name clipboard support.

# The primary device attributes reply has ;52 only with set-clipboard on.

. ./input-common.inc

check_reply()
{
	value=$1
	want=$2

	$TMUX kill-server 2>/dev/null
	sleep 0.1
	$TMUX new-session -d -x 1 -y 1 -s test-setup "$INPUT_HOLD" || exit 1
	$TMUX set-option -s set-clipboard "$value" || exit 1
	$TMUX new-session -d -x 40 -y 3 -s reply \
	    "stty raw -echo; printf '\\033[c'; cat -v" || exit 1
	i=0
	got=
	while [ "$got" != "$want" ] && [ $i -lt 50 ]; do
		sleep 0.1
		# A build with images has ;4 too.
		got=$($TMUX capture-pane -p -t reply: | head -1 | sed 's/;4//')
		i=$((i + 1))
	done
	if [ "$got" != "$want" ]; then
		echo "FAIL: set-clipboard $value: reply is '$got'"
		exit_status=1
	fi
}

check_reply off '^[[?1;2c'
check_reply external '^[[?1;2c'
check_reply on '^[[?1;2;52c'

exit $exit_status
