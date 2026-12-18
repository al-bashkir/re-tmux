#!/bin/sh

# A client that is not UTF-8 gets the box drawing characters of a pane as
# ACS characters, and any other wide character as underscores. The outer
# server reads what the client wrote and holds the ACS keys as plain letters.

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

# Light and heavy box drawing characters, a three byte character that has
# no ACS key, a bullet (two bytes) and a character of two bytes that has
# none.
$INNER new-session -d -s inner -x20 -y5 \
	"printf '\342\224\200\342\224\202\342\224\214\342\225\224\342\206\222\302\267\303\251\n'; exec sleep 100" || exit 1
$INNER set-option -g status off || exit 1

client_command="env -i PATH=/bin:/usr/bin TERM=screen LC_ALL=C $TEST_TMUX -LtestI$$ -f/dev/null attach-session -t inner"
$OUTER new-session -d -s outer -x20 -y5 "$client_command" || exit 1
$OUTER set-option -g status off || exit 1

want='qxll_~_'
i=0
while [ "$i" -lt 50 ]; do
	got=$($OUTER capture-pane -p -t outer | sed -n 1p)
	[ "$got" = "$want" ] && break
	sleep 0.1
	i=$((i + 1))
done
[ "$i" -lt 50 ] || fail "the first line is '$got', not '$want'"

exit 0
