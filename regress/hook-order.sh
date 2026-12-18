#!/bin/sh

# The commands of an after hook go in the queue right behind the command that
# fired it, in the order of the array, and before the next command of the same
# list. A command that a hook runs fires no hook of its own. A hook that is
# not a hook of the command does not run. A hook that is fired outside of a
# command (a bell, here) runs at the end of the server queue.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
. ./regress-common.inc

fail()
{
	echo "$*" >&2
	stop_server $TMUX
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"

# Two commands in the hook array, one in each index: the output of the list
# is the command, its hooks in the order of the array, then the next command.
$TMUX set-hook -g after-display-message 'display-message -p h1' ||
	fail "set-hook failed"
$TMUX set-hook -ga after-display-message 'display-message -p h2' ||
	fail "set-hook -a failed"
$TMUX set-hook -g 'after-display-message[5]' 'display-message -p h3 ; display-message -p h4' ||
	fail "set-hook [5] failed"
got=$($TMUX display-message -p a \; display-message -p b | tr '\n' ' ')
want "order" "$got" "a h1 h2 h3 h4 b h1 h2 h3 h4 "

# The hook of another command does not run, and an empty hook runs nothing.
$TMUX set-hook -g after-set-option 'display-message -p set' ||
	fail "set-hook after-set-option failed"
got=$($TMUX display-message -p a \; set -g @x 1 \; display-message -p b | tr '\n' ' ')
want "other hook" "$got" "a h1 h2 h3 h4 set b h1 h2 h3 h4 "
$TMUX set-hook -gu after-display-message || fail "set-hook -u failed"
$TMUX set-hook -gu after-set-option || fail "set-hook -u failed"
got=$($TMUX display-message -p a \; display-message -p b | tr '\n' ' ')
want "no hook" "$got" "a b "

# A hook with a command that has a hook of its own: that hook does not run.
$TMUX set-hook -g after-display-message 'display-message -p once' ||
	fail "set-hook failed"
got=$($TMUX display-message -p a | tr '\n' ' ')
want "no hook in a hook" "$got" "a once "
$TMUX set-hook -gu after-display-message || fail "set-hook -u failed"

# No command: the bell fires alert-bell with no command item, and the hook runs
# at the end of the server queue.
$TMUX set -g bell-action any || fail "set bell-action failed"
$TMUX set-hook -g alert-bell 'set -g @bell 1 ; set -ag @bell 2' ||
	fail "set-hook alert-bell failed"
$TMUX new-window -d 'sleep 1; printf "\007"; sleep 100' ||
	fail "new-window failed"
i=0
while [ $i -lt 100 ]; do
	[ "$($TMUX show -gqv @bell)" = "12" ] && break
	sleep 0.1
	i=$((i + 1))
done
want "bell" "$($TMUX show -gqv @bell)" 12

exit 0
