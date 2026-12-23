#!/bin/sh
# Fails on tmux 3.8 on purpose: the cause of an empty size is "empty"; 3.8 does not check for one.

# An empty value for an argument that may be a percentage (new-pane -x -y -X
# -Y, split-window -l, move-pane -X, resize-pane -x) is an error and does not
# stop the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX new-pane -d || exit 1

for flag in -x -y -X -Y; do
	out=$($TMUX new-pane $flag '' 2>&1)
	case "$out" in "position empty") ;; *) fail "new-pane $flag '': $out" ;; esac
	$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by new-pane $flag ''"
done

out=$($TMUX split-window -l '' 2>&1)
case "$out" in "invalid tiled geometry empty") ;; *) fail "split-window -l '': $out" ;; esac
$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by split-window -l ''"

out=$($TMUX resize-pane -x '' 2>&1)
case "$out" in "width empty") ;; *) fail "resize-pane -x '': $out" ;; esac

out=$($TMUX move-pane -t :.1 -X '' 2>&1)
case "$out" in "position empty") ;; *) fail "move-pane -X '': $out" ;; esac
$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by move-pane -X ''"

$TMUX kill-server 2>/dev/null
exit 0
