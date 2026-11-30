#!/bin/sh

# initial-repeat-time sets the repeat time used the first time a repeating key
# is pressed; later presses of the same key use repeat-time.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y24 cat || exit 1
$TMUX set -g repeat-time 2000 || exit 1
$TMUX set -g initial-repeat-time 300 || exit 1
$TMUX bind -r a set -gF @c "#{e|+:#{@c},1}" || exit 1

# run <keys...>: count how many times the repeating binding ran.
run() {
	$TMUX set -g @c 0
	(for k in "$@"; do
		case $k in
		sleep) sleep 1 ;;
		*) echo "send-keys -K $k" ;;
		esac
	done; sleep 1) | $TMUX -C attach >/dev/null
	$TMUX show -gv @c
}

# First press: repeat window is 300ms, so the press after 1s is not repeated.
[ "$(run 'C-b a' sleep a)" = 1 ] || exit 1
# Same key again at once: repeat-time (2000ms) applies, so it repeats after 1s.
[ "$(run 'C-b a' a sleep a)" = 3 ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
