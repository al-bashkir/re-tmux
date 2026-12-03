#!/bin/sh

# A terminal reply with nothing in it (an OSC 10 or 11 colour reply, an
# extended device attributes reply, an OSC 52 reply with an empty or very short
# clipboard) is read and dropped. It must not stop the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The outer server is the terminal of the client: what is sent to its pane is
# what the client reads from its terminal.
$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
for reply in '\033]10;\007' '\033]11;\007' '\033]10;\033\\' '\033]52;;\007' '\033]52;c;\007' \
    '\033]52;c;ab\007' '\033P>|\033\\' '\033]4;1;\007'; do
	$TMUX2 send-keys -l "$(printf "$reply")" || exit 1
	sleep 0.3
	$TMUX has-session 2>/dev/null || fail "server stopped after the reply: $reply"
	[ "$($TMUX lsc | wc -l)" = 1 ] || fail "client gone after the reply: $reply"
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
