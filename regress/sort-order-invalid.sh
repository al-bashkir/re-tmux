#!/bin/sh

# An unknown -O is an error ("invalid sort order") for every command that
# takes it; a known one is not.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX set-buffer x || exit 1

for cmd in list-buffers list-clients list-keys list-panes list-sessions \
	list-windows choose-tree choose-buffer choose-client; do
	out=$($TMUX $cmd -O bogus 2>&1)
	[ $? -ne 0 ] && [ "$out" = "invalid sort order" ] || {
		echo "$cmd -O bogus: $out"
		exit 1
	}
done

for cmd in list-buffers list-clients list-keys list-panes list-sessions \
	list-windows; do
	$TMUX $cmd -O name >/dev/null || exit 1
done

$TMUX kill-server 2>/dev/null
exit 0
