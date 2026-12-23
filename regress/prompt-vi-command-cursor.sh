#!/bin/sh
# Fails on tmux 3.8 on purpose: the vi cursor can go after the last character there.

# In the command mode of a prompt with vi keys, the cursor stays on the last
# character. This is so in the status prompt and in a pane prompt.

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

wait_value()
{
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX show -gqv @x)
		[ "$got" = "$1" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

$TMUX new-session -d -x80 -y24 cat || exit 1
$TMUX set -g status-keys vi || exit 1
$OUTER new-session -d -x80 -y24 "$TMUX attach" || exit 1
i=0
while [ -z "$($TMUX list-clients 2>/dev/null)" ]; do
	[ "$i" -lt 50 ] || fail "the client did not attach"
	sleep 0.2
	i=$((i + 1))
done

# run NAME FLAGS KEYS WANT: type KEYS at a prompt that starts with "abc".
run()
{
	name=$1
	flags=$2
	keys=$3
	want=$4
	$TMUX set -gu @x
	$TMUX command-prompt -b $flags -I abc 'set -g @x "%%"' || exit 1
	sleep 0.5
	for key in $keys; do
		$OUTER send-keys "$key" || exit 1
		sleep 0.2
	done
	$OUTER send-keys Enter || exit 1
	wait_value "$want" || fail "$name: got '$got', want '$want'"
}

for flags in '' -P; do
	# Escape enters command mode; x deletes the character at the cursor.
	run "end $flags" "$flags" 'Escape $ x' ab
	run "right $flags" "$flags" 'Escape l l x' ab
	run "delete at end $flags" "$flags" 'Escape $ x x' a
done

exit 0
