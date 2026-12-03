#!/bin/sh

# The history of the prompts is shared by the clients. When it shrinks under a
# prompt that has walked back in it (the history is cleared and another client
# adds one line), Up and Down must not read outside the list.
# Fails on tmux 3.8 on purpose: C reads outside the list (the index wraps) and
# the server stops.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX3 kill-server 2>/dev/null
	exit 1
}
# The prompt is the last line of the outer screen.
line() { $TMUX2 capture-pane -p | tail -1; }

$TMUX new -d -x70 -y10 cat || exit 1
$TMUX set -s escape-time 0 || exit 1
# The width tells the two clients apart.
$TMUX2 new -d -x70 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
$TMUX3 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
i=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" != 2 ] && [ $i -lt 50 ]; do
	sleep 0.2
	i=$((i + 1))
done
c1=$($TMUX list-clients -F '#{client_name} #{client_width}' | while read n w; do [ "$w" = 70 ] && echo "$n"; done)
c2=$($TMUX list-clients -F '#{client_name} #{client_width}' | while read n w; do [ "$w" = 60 ] && echo "$n"; done)
[ -n "$c1" ] && [ -n "$c2" ] || fail "clients: '$c1' '$c2'"

# Three lines of history from the first client.
for w in a b c; do
	$TMUX command-prompt -b -t "$c1" -p '>' || fail "command-prompt"
	sleep 0.3
	$TMUX2 send-keys -l "$w"
	$TMUX2 send-keys Enter
	sleep 0.3
done

# Walk back to the first line, then shrink the history under the prompt.
$TMUX command-prompt -b -t "$c1" -p '>' || fail "command-prompt"
sleep 0.3
$TMUX2 send-keys Up Up Up
sleep 0.3
[ "$(line)" = "> a" ] || fail "after three Up: '$(line)'"
$TMUX clear-prompt-history || fail "clear-prompt-history"
$TMUX command-prompt -b -t "$c2" -p '>' || fail "command-prompt"
sleep 0.3
$TMUX3 send-keys -l x
$TMUX3 send-keys Enter
sleep 0.3

$TMUX2 send-keys Up
sleep 0.3
$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by Up"
$TMUX2 send-keys Down
sleep 0.3
$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by Down"
[ "$(line)" = ">" ] || fail "after Down: '$(line)', want '>'"
$TMUX2 send-keys Escape
sleep 0.3

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null
exit 0
