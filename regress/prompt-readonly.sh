#!/bin/sh

# A read-only client cannot run a command through a prompt: the prompt of the
# status line (command-prompt, confirm-before) that is open on it, a pane
# prompt (command-prompt -P) and the prompts of choose-tree (kill, command)
# take no key from it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
alive() { $TMUX display -p alive >/dev/null 2>&1 || fail "server stopped: $1"; }

$TMUX new -d -x60 -y10 -s s cat || exit 1
$TMUX neww -d cat || exit 1
$TMUX set -s escape-time 0
$TMUX set -g @r none
# The only client is read-only.
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach -r -t s:0" || exit 1
sleep 1
c=$($TMUX list-clients -F '#{client_name}')
[ -n "$c" ] || fail "no client"

keys() {
	for k in "$@"; do
		$TMUX2 send-keys "$k"
		sleep 0.1
	done
	sleep 0.3
}
unchanged() {
	[ "$($TMUX show -gqv @r)" = none ] || fail "$1: a command ran (@r is '$($TMUX show -gqv @r)')"
	alive "$1"
}

# The prompt of the status line.
$TMUX command-prompt -b -t "$c" -p '>' "set -g @r '%%'" || fail "command-prompt"
sleep 0.3
keys z z Enter
unchanged "command-prompt"

# confirm-before.
$TMUX confirm-before -b -t "$c" -p 'sure? ' "set -g @r yes"
sleep 0.3
keys y Enter
unchanged "confirm-before"

# A pane prompt.
$TMUX command-prompt -P -b -t "$c" -p '>' "set -g @r '%%'" || fail "command-prompt -P"
sleep 0.3
keys z z Enter
unchanged "command-prompt -P"

# The prompts of choose-tree: search, the command prompt, kill of a window.
$TMUX choose-tree -t s:0.0 -w || fail "choose-tree"
sleep 0.5
keys / a Enter
keys : "set -g @r x" Enter
keys x y
keys X y
unchanged "choose-tree"
[ "$($TMUX list-windows -t s | wc -l)" = 2 ] || fail "a window was killed"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ -z "$(ls server-panic-*.txt 2>/dev/null)" ] || fail "a panic"
exit 0
