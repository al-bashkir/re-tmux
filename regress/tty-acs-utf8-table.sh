#!/bin/sh

# A UTF-8 client draws a character of the alternate character set with the
# UTF-8 string of the ACS table. A character that is not in the table (a
# capital letter) is drawn as it is. The outer server reads what the client
# wrote.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	$OUTER kill-server 2>/dev/null
	$INNER kill-server 2>/dev/null
}
trap cleanup 0 1 15

cleanup

# Line drawing characters, a capital letter that has no entry, the bullet
# and the last entry of the table.
$INNER new-session -d -s inner -x20 -y5 \
	"printf '\033(0qxlmA~z\033(B\n'; exec sleep 100" || exit 1
$INNER set-option -g status off || exit 1

client_command="env -i PATH=/bin:/usr/bin TERM=screen LC_ALL=C.UTF-8 $TEST_TMUX -LtestI$$ -f/dev/null attach-session -t inner"
$OUTER new-session -d -s outer -x20 -y5 "$client_command" || exit 1
$OUTER set-option -g status off || exit 1

want='─│┌└A·≥'
i=0
while [ "$i" -lt 50 ]; do
	got=$($OUTER capture-pane -p -t outer | sed -n 1p)
	[ "$got" = "$want" ] && break
	sleep 0.1
	i=$((i + 1))
done
[ "$i" -lt 50 ] || fail "the first line is '$got', not '$want'"

exit 0
