#!/bin/sh

# Bytes that are not valid UTF-8 typed in a pane (a byte of 0x80 or more that
# does not start a character is a key that is not a character), in copy mode
# and in choose-tree do not stop the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX set -s escape-time 0 || exit 1
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

for bytes in '\377' '\300\200' '\355\240\200' '\200' '\303'; do
	$TMUX2 send-keys -l "$(printf "$bytes")"
	sleep 0.3
	$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by '$bytes' in a pane"

	$TMUX copy-mode || fail "copy-mode"
	$TMUX2 send-keys -l "$(printf "$bytes")"
	sleep 0.3
	$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by '$bytes' in copy mode"
	$TMUX send-keys -X cancel 2>/dev/null

	$TMUX choose-tree || fail "choose-tree"
	$TMUX2 send-keys -l "$(printf "$bytes")"
	sleep 0.3
	$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by '$bytes' in choose-tree"
	$TMUX send-keys -X cancel 2>/dev/null
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
