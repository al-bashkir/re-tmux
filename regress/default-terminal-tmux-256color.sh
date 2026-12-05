#!/bin/sh

# The default of default-terminal is tmux-256color, as tmux 3.8 built on a
# host that has this terminfo entry: show-options prints it, and a new pane
# gets it in TERM.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp) || exit 1
trap 'rm -f "$OUT"; $TMUX kill-server 2>/dev/null' 0

$TMUX -f/dev/null new -d -x40 -y10 "echo \"\$TERM\" >$OUT; cat" || exit 1
sleep 1

v=$($TMUX show -sv default-terminal)
if [ "$v" != "tmux-256color" ]; then
	echo "default-terminal: got '$v', want 'tmux-256color'"
	exit 1
fi
v=$(cat "$OUT")
if [ "$v" != "tmux-256color" ]; then
	echo "TERM in the pane: got '$v', want 'tmux-256color'"
	exit 1
fi
exit 0
