#!/bin/sh
# Fails on tmux 3.8 on purpose: a control client has black as its colours there.

# A control client reports no terminal colours, so a pane that asks for the
# background colour with only a control client attached gets no reply.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestB$$ -f/dev/null"
TMP=$(mktemp) || exit 1
trap '$TMUX kill-server 2>/dev/null; $OUTER kill-server 2>/dev/null; rm -f $TMP' EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_until()
{
	i=0
	while [ "$i" -lt 50 ]; do
		eval "$1" && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

$TMUX new-session -d -x80 -y24 cat || exit 1
$OUTER new-session -d -x80 -y24 "$TMUX -C attach" || exit 1
wait_until '[ "$($TMUX list-clients -F "#{client_control_mode}")" = 1 ]' ||
	fail "no control client"

# Ask for the background colour, then for the cursor position as a marker: a
# colour reply would come first.
$TMUX new-window -d -n q "stty raw -echo; printf '\033]11;?\007\033[6n'; exec cat -v >$TMP" ||
	exit 1
wait_until 'grep -q R $TMP' || fail "no reply"
grep -q 'rgb:' $TMP && fail "colour reply: $(cat $TMP)"

exit 0
