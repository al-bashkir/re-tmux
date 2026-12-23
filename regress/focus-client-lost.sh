#!/bin/sh
# Fails on tmux 3.8 on purpose: it sends no focus out when the terminal of a client goes away.

# A pane that asked for focus events gets focus out when the terminal of the
# only client that shows it goes away.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestB$$ -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	$OUTER kill-server 2>/dev/null
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_pane()
{
	i=0
	while [ "$i" -lt 50 ]; do
		$TMUX capture-pane -p | grep -q "$1" && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

$TMUX new-session -d -x80 -y24 'stty raw -echo; printf "\033[?1004hready "; exec cat -v' ||
	exit 1
$TMUX set -g focus-events on || exit 1
wait_pane ready || fail "no pane output"

$OUTER new-session -d -x80 -y24 "$TMUX attach" || exit 1
# The client gets focus from the terminal of the outer server.
wait_pane '\^\[\[I' || fail "no focus in"

$OUTER kill-server || exit 1
wait_pane '\^\[\[O' || fail "no focus out"

exit 0
