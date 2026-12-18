#!/bin/sh

# The name of a program in a pane (#{pane_current_command}, the name that
# automatic-rename gives to a window): the first word of the name, without
# leading spaces and dashes and without the characters at its end that are
# neither a letter, a digit nor a punctuation mark (a byte of a character with
# more than one byte is one of them). A name that is not valid UTF-8 is no name.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -LtestPN$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
}
trap cleanup EXIT

$TMUX new-session -d -s t sleep 100 || fail "new-session failed"

# check NAME WANT: run a copy of sleep with this name in a new window, and
# compare the program name that the format gives with WANT (a printf format).
n=0
check()
{
	n=$((n + 1))
	mkdir "$DIR/$n" || fail "mkdir failed"
	cp /bin/sleep "$DIR/$n/$1" || fail "cannot copy sleep"
	$TMUX new-window -d -t t: "exec \"$DIR/$n/$1\" 100" ||
		fail "new-window '$1' failed"
	pid=$($TMUX display-message -p -t t:'{end}' '#{pane_pid}')
	i=0
	while [ "$(readlink /proc/$pid/exe)" != "$DIR/$n/$1" ]; do
		i=$((i + 1))
		[ $i -lt 100 ] || fail "the program '$1' did not start"
		sleep 0.1
	done
	got=$($TMUX display-message -p -t t:'{end}' '#{pane_current_command}' |
		od -An -c)
	want=$(printf -- "$2\n" | od -An -c)
	[ "$got" = "$want" ] || fail "program '$1': got '$got', want '$want'"
}

check plain 'plain'
check -dash '-dash'
check 'with space' 'with'
check 'trail~~' 'trail~~'
check 'exec x' 'exec'
check '#(cmd)' '#(cmd)'
check "$(printf 'caf\303\251')" 'caf'
check "$(printf 'a\377')" 'a'
check "$(printf '\377bad')" ''
check "$(printf 'a\377b')" ''

exit 0
