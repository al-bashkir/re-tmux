#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 keeps its own directory when it cannot read it.
#
# The directory that the server started in is removed: a new pane still starts in the directory
# that it is given.

PATH=/bin:/usr/bin
TERM=screen

. ./regress-common.inc
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TEST_TMUX=$(readlink -f "$TEST_TMUX")
TMUX="$TEST_TMUX -Ltest -f/dev/null"
stop_server $TMUX

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -rf "$DIR"' 0 1 15
mkdir "$DIR/gone" "$DIR/new" || exit 1

cd "$DIR/gone" || exit 1
$TMUX new-session -d -s main 'sleep 100' || exit 1
cd "$DIR" || exit 1
rmdir "$DIR/gone" || exit 1

$TMUX new-window -d -c "$DIR/new" "pwd >'$DIR/out.tmp'; mv '$DIR/out.tmp' '$DIR/out'; sleep 100" || exit 1
wait_until test -f "$DIR/out" || exit 1
[ "$(cat "$DIR/out")" = "$DIR/new" ] || {
	echo "the pane started in '$(cat "$DIR/out")'"
	exit 1
}
exit 0
