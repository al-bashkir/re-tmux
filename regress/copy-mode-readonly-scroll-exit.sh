#!/bin/sh

# A read-only client in copy mode cannot use scroll-exit-on, scroll-exit-off
# or scroll-exit-toggle: they change the mode, so the client gets
# "client is read-only".

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 "seq 1 30; sleep 100" || exit 1
$TMUX set -g mode-keys vi \; set -g display-time 3000 || exit 1
$TMUX bind -Tcopy-mode-vi F1 send -X scroll-exit-on \; \
    bind -Tcopy-mode-vi F2 send -X scroll-exit-off \; \
    bind -Tcopy-mode-vi F3 send -X scroll-exit-toggle || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach -r" || exit 1
sleep 1

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX2 send-keys C-b '[' || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || fail "no copy mode"

for k in F1 F2 F3; do
	$TMUX2 send-keys $k || exit 1
	sleep 0.5
	$TMUX2 capture-pane -p | grep -q 'client is read-only' ||
		fail "$k was not refused"
	# Clear the message before the next key.
	$TMUX2 send-keys k || exit 1
	sleep 0.5
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
