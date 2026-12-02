#!/bin/sh

# set-hook -B -T name:what:format runs the hook only when the new value of the
# format is true (tmux f3c6b4f1a3). Without -T the hook runs for every change.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
val() { $TMUX show -gqv "$1" 2>&1; }
# The hooks may need up to two checks, one second apart.
wait_for() {
	i=0
	while [ $i -lt 30 ]; do
		[ "$(val "$1")" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.2
	done
	fail "$1: '$(val "$1")', not '$2'"
}

$TMUX new -d -x80 -y24 -s one 'sleep 100' || exit 1
$TMUX set -g @flag 0 || fail "set @flag"
$TMUX set -g @t '' || fail "set @t"
$TMUX set -g @all '' || fail "set @all"

$TMUX set-hook -g -T -B '@h_true::#{@flag}' 'set -ga @t "[#{hook_value}]"' || fail "set-hook -B -T"
$TMUX set-hook -g -B '@h_all::#{@flag}' 'set -ga @all "[#{hook_value}]"' || fail "set-hook -B"
[ "$($TMUX show-hooks -g -B @h_true)" = '@h_true::#{@flag}' ] || fail "show-hooks -B: $($TMUX show-hooks -g -B @h_true)"
sleep 1.5

# False to true: both hooks run.
$TMUX set -g @flag 1 || fail "set @flag 1"
wait_for @t '[1]'
wait_for @all '[1]'

# True to false: only the hook without -T runs.
$TMUX set -g @flag 0 || fail "set @flag 0"
wait_for @all '[1][0]'
sleep 1.5
[ "$(val @t)" = '[1]' ] || fail "-T hook ran for a false value: $(val @t)"

# Any true value counts, and a change to another true value runs the hook.
$TMUX set -g @flag yes || fail "set @flag yes"
wait_for @t '[1][yes]'
$TMUX set -g @flag 2 || fail "set @flag 2"
wait_for @t '[1][yes][2]'

# The empty string is false.
$TMUX set -g @flag '' || fail "set @flag empty"
wait_for @all '[1][0][yes][2][]'
sleep 1.5
[ "$(val @t)" = '[1][yes][2]' ] || fail "-T hook ran for an empty value: $(val @t)"

# A hook that is removed does not run.
$TMUX set-hook -g -u -B '@h_true' || fail "set-hook -u -B"
$TMUX set -g @flag 3 || fail "set @flag 3"
wait_for @all '[1][0][yes][2][][3]'
[ "$(val @t)" = '[1][yes][2]' ] || fail "the removed hook ran: $(val @t)"

$TMUX kill-server 2>/dev/null
exit 0
