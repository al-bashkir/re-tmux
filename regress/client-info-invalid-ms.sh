#!/bin/sh

# A terminal whose Ms capability does not use both of its parameters (%p1 for
# the clipboard name, %p2 for the data) cannot set the clipboard: tmux ignores
# the capability and the info view of choose-client says "unavailable: [Ms]
# invalid" (tmux bd483a63cf "Ignore Ms if it is invalid (for example no %p1)
# and report in client mode"). A terminal with no Ms says "missing".

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

# stop: kill both servers and wait until their processes are gone. A server
# that is still stopping closes new connections, so a command sent to it fails
# with "server exited unexpectedly". The pids are read first, because the outer
# server also stops by itself when the inner client exits.
stop() {
	pids="$($TMUX display -p '#{pid}' 2>/dev/null) $($TMUX2 display -p '#{pid}' 2>/dev/null)"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	for pid in $pids; do
		n=0
		while kill -0 "$pid" 2>/dev/null && [ $n -lt 100 ]; do
			sleep 0.1
			n=$((n + 1))
		done
	done
}
stop

fail() { echo "$1"; $TMUX2 capture-pane -p -t a; stop; exit 1; }

# run_case OVERRIDE: attach a client with the override for Ms (an empty
# override leaves the Ms of the terminal) and show the info view of the client.
run_case() {
	stop
	$TMUX new -d -x100 -y60 -s main cat || exit 1
	$TMUX set -g status off || exit 1
	[ -z "$1" ] || $TMUX set -ga terminal-overrides ",xterm-256color:$1" || exit 1
	$TMUX2 new -d -x100 -y60 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
	sleep 1
	$TMUX choose-client -i -t main:0.0 || exit 1
	sleep 1
}
# count text: how many lines of the outer screen hold the text.
count() { $TMUX2 capture-pane -p -t a | grep -c "$1"; }

# The Ms of xterm-256color has both parameters: the clipboard is available.
run_case ''
[ "$(count 'unavailable: \[Ms\]')" = 0 ] || fail "default: Ms unavailable"

# No %p1: invalid, for set-clipboard and for get-clipboard.
run_case 'Ms=\E]52;;%p2%s\007'
[ "$(count 'unavailable: \[Ms\] invalid')" = 2 ] || fail "no %p1: not invalid"
[ "$(count 'unavailable: \[Ms\] missing')" = 0 ] || fail "no %p1: missing"

# Empty: invalid.
run_case 'Ms='
[ "$(count 'unavailable: \[Ms\] invalid')" = 2 ] || fail "empty: not invalid"

# Valid, with both parameters.
run_case 'Ms=\E]52;%p1%s;%p2%s\007'
[ "$(count 'unavailable: \[Ms\]')" = 0 ] || fail "valid: Ms unavailable"

# The capability removed: missing, not invalid.
run_case 'Ms@'
[ "$(count 'unavailable: \[Ms\] missing')" = 2 ] || fail "removed: not missing"
[ "$(count 'unavailable: \[Ms\] invalid')" = 0 ] || fail "removed: invalid"

stop
exit 0
