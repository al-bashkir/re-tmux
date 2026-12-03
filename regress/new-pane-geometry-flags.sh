#!/bin/sh

# new-pane makes a floating pane and takes -x width, -y height, -X x-position
# and -Y y-position for it; with -L it makes a tiled pane. split-window does
# not take them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1

flags() { $TMUX list-panes -F '#{pane_floating_flag}' | tr '\n' ' '; }

$TMUX new-pane -d -x 20 -y 5 -X 3 -Y 2 'sleep 100' || fail "new-pane -x -y -X -Y"
[ "$(flags)" = "0 1 " ] || fail "flags for -x -y -X -Y: $(flags)"
$TMUX new-pane -d -x 50% -y 50% 'sleep 100' || fail "new-pane -x 50% -y 50%"
[ "$(flags)" = "0 1 1 " ] || fail "flags for -x 50% -y 50%: $(flags)"
$TMUX new-pane -d -L 'sleep 100' || fail "new-pane -L"
[ "$(flags)" = "0 0 1 1 " ] || fail "flags for -L: $(flags)"

$TMUX split-window -d -x 20 'sleep 100' 2>/dev/null && fail "split-window -x"

# A bad size or position is an error that names the argument.
out=$($TMUX new-pane -d -x abc 'sleep 100' 2>&1) && fail "new-pane -x abc"
case "$out" in
*invalid*) ;;
*) fail "bad width: '$out'" ;;
esac
[ "$(flags)" = "0 0 1 1 " ] || fail "flags after the errors: $(flags)"

$TMUX kill-server 2>/dev/null
exit 0
