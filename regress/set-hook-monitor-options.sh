#!/bin/sh

# The command of a hook of set-hook -B is the value of the option in the options
# that the monitor was set in (the session, the window or the pane of -t, or the
# global ones), not the value of another option of the same name. Its text is
# expanded with hook_value and hook_last.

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

val() { $TMUX show-options -gqv "$1" 2>&1; }

# wait_for OPTION VALUE: the monitors are checked once a second.
wait_for()
{
	i=0
	while [ $i -lt 60 ]; do
		[ "$(val "$1")" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.2
	done
	fail "$1: got '$(val "$1")', want '$2'"
}

$TMUX new-session -d -s one -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s two -x 80 -y 24 sleep 100 || fail "new-session two failed"
$TMUX split-window -d -t one:0 sleep 100 || fail "split-window failed"

# Each place has an option of the same name, and a global one too.
$TMUX set-hook -g @same 'set -g @which global' || fail "set-hook global failed"
$TMUX set-hook -t two -B '@same::#{session_name}' \
	'set -g @which "session:#{hook_last}>#{hook_value}"' ||
	fail "set-hook -B in a session failed"
wid=$($TMUX display-message -p -t one:0 '#{window_id}') || fail "window_id failed"
pid=$($TMUX display-message -p -t one:0.1 '#{pane_id}') || fail "pane_id failed"
$TMUX set-hook -w -t one:0 -B "@same:$wid:#{window_name}" \
	'set -g @which2 "window:#{hook_value}"' ||
	fail "set-hook -B in a window failed"
$TMUX set-hook -p -t one:0.1 -B "@same:$pid:#{pane_title}" \
	'set -g @which3 "pane:#{hook_value}"' ||
	fail "set-hook -B in a pane failed"
sleep 1.5

$TMUX rename-session -t two three || fail "rename-session failed"
wait_for @which "session:two>three"
$TMUX rename-window -t one:0 wnew || fail "rename-window failed"
wait_for @which2 "window:wnew"
$TMUX select-pane -t one:0.1 -T ptitle || fail "select-pane -T failed"
wait_for @which3 "pane:ptitle"

# The global option was not run by any of them, and each place still has its
# own subscription.
want='@same::#{session_name}'
[ "$($TMUX show-hooks -t three -B)" = "$want" ] || fail "session: $($TMUX show-hooks -t three -B)"
want="@same:$wid:#{window_name}"
[ "$($TMUX show-hooks -w -t one:0 -B)" = "$want" ] || fail "window: $($TMUX show-hooks -w -t one:0 -B)"
want="@same:$pid:#{pane_title}"
[ "$($TMUX show-hooks -p -t one:0.1 -B)" = "$want" ] || fail "pane: $($TMUX show-hooks -p -t one:0.1 -B)"
[ "$($TMUX show-hooks -g @same)" = '@same "set -g @which global"' ] ||
	fail "global: $($TMUX show-hooks -g @same)"

exit 0
