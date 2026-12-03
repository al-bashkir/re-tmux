#!/bin/sh

# With status-keys vi, Escape in insert mode goes to command mode and moves
# the cursor left by one, like vi. Escape in command mode stays in it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX set -g status-keys vi || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

# prompt keys...: run a prompt, send the keys one at a time (a quick Escape
# and key would be one Meta key), return what the prompt got.
prompt() {
	$TMUX set -g @v none
	$TMUX command-prompt -b "set -g @v '%%'" || exit 1
	sleep 1
	for k in "$@"; do
		$TMUX2 send-keys "$k"
		sleep 0.7
	done
	sleep 0.5
	$TMUX show -gv @v
}

# The cursor is on the last character after Escape: i inserts before it.
v=$(prompt a b c Escape i Z Enter)
[ "$v" = abZc ] || { echo "one Escape: $v"; exit 1; }
# A second Escape does nothing.
v=$(prompt a b c Escape Escape i Z Enter)
[ "$v" = abZc ] || { echo "two Escape: $v"; exit 1; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
