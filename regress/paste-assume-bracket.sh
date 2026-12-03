#!/bin/sh

# The guess that fast keys are a paste (assume-paste-time) is off if the
# terminal supports bracketed paste: keys sent fast still run their bindings.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# Send the keys "a b x" fast to an inner client started with the options $1
# and print the option @hit that the root binding of x sets.
try() {
	$TMUX -f/dev/null new -d -x40 -y10 "stty raw -echo; cat >/dev/null" || exit 1
	$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=vt100 $TMUX -u $1 attach" || exit 1
	$TMUX set -g assume-paste-time 500 || exit 1
	$TMUX bind -n x set -g @hit 1 || exit 1
	sleep 1
	$TMUX2 send-keys -H 61 62 78 || exit 1
	sleep 1
	$TMUX show -gqv @hit
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
}

# The terminal supports bracketed paste: nothing is taken as a paste.
[ "$(try '-T bpaste')" = 1 ] || fail "binding not run with bpaste"
exit 0
