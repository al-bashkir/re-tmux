#!/bin/sh

# Tab in a prompt completes only the command at the start of a command prompt:
# not an option name or a layout name after the command, not a session or a
# window in a -t or -s flag, and not in a prompt of another type.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The prompt is the last line of the outer screen.
line() { $TMUX2 capture-pane -p | tail -1; }

$TMUX new -d -x60 -y10 -s mainsession cat || exit 1
$TMUX new -d -x60 -y10 -s other cat || exit 1
# An Escape that ends a prompt must not be taken with the keys that come next.
$TMUX set -s escape-time 0 || exit 1
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach -t mainsession" || exit 1
sleep 1

# $1: the type of the prompt, $2: the text typed, $3: the last line after Tab.
t() {
	$TMUX command-prompt -b -T "$1" -p '>' || fail "command-prompt -T $1"
	sleep 0.5
	$TMUX2 send-keys -l "$2"
	$TMUX2 send-keys Tab
	sleep 0.5
	got=$(line)
	$TMUX2 send-keys Escape
	sleep 1
	[ "$got" = "$3" ] || fail "type $1, typed '$2': '$got', want '$3'"
}

# The command at the start is completed (one match: with a space).
t command 'new-w' '> new-window'
# Not an option name, a layout name, a session or a window.
t command 'set-option stat' '> set-option stat'
t command 'select-layout even-h' '> select-layout even-h'
t command 'switch-client -t main' '> switch-client -t main'
t command 'switch-client -t mainsession:' '> switch-client -t mainsession:'
# Not in a prompt of another type (the target types of 3.6 are not in 3.8).
t search 'new-w' '> new-w'

$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
