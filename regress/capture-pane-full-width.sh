#!/bin/sh
# Fails on tmux 3.8 on purpose: capture-pane -N gives the full width of each line.

# With -N, capture-pane pads each line with spaces up to the pane width, also
# past the last cell that was written. With -e, the spaces have the default
# attributes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail() {
	echo "$*"
	exit 1
}

trap 'stop_server $TMUX' 0

stop_server $TMUX
$TMUX new -d -x8 -y3 \
    "printf 'ab\r\n\033[31mcd'; printf '\033]2;ready\007'; exec sleep 100" ||
    fail "new failed"
wait_for_output ready $TMUX display -p '#{pane_title}' || fail "not ready"

# lines OPTIONS: the captured lines, each with "|" after it.
lines() {
	$TMUX capture-pane -p $1 | sed 's/$/|/' | cat -v | tr '\n' ' '
}

check() {
	got=$(lines "$1")
	[ "$got" = "$2" ] || fail "$1: '$got', not '$2'"
}

check -N 'ab      | cd      |         | '
check '-N -T' 'ab| cd| | '
check '-e -N' 'ab      | ^[[31mcd^[[39m      |         | '
check '' 'ab| cd| | '

exit 0
