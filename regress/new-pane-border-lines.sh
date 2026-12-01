#!/bin/sh

# new-pane -B sets the pane-border-lines of the floating pane (tmux a41e6e2ed2).
# The option has pane scope: the border of the pane is drawn with its lines,
# the other floating panes and the tiled panes use the window value.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1

$TMUX new-pane -d -B double -x 20 -y 6 -X 40 -Y 5 'echo FLOAT2; sleep 100' || fail "new-pane -B double"
$TMUX new-pane -d -x 20 -y 6 -X 10 -Y 14 'echo FLOAT3; sleep 100' || fail "new-pane"
$TMUX new-pane -d -B heavy -x 20 -y 6 -X 10 -Y 3 'echo FLOAT4; sleep 100' || fail "new-pane -B heavy"
[ "$($TMUX show -p -t %1 -v pane-border-lines)" = double ] || fail "%1: '$($TMUX show -p -t %1 -v pane-border-lines)'"
[ "$($TMUX show -p -t %2 -v pane-border-lines)" = "" ] || fail "%2: '$($TMUX show -p -t %2 -v pane-border-lines)'"
[ "$($TMUX show -pA -t %2 -v pane-border-lines)" = single ] || fail "%2 inherited: '$($TMUX show -pA -t %2 -v pane-border-lines)'"
[ "$($TMUX show -p -t %3 -v pane-border-lines)" = heavy ] || fail "%3: '$($TMUX show -p -t %3 -v pane-border-lines)'"

$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# count CHAR: the number of rows of the outer screen with the character.
count() { $TMUX2 capture-pane -p -t a | grep -c -F -e "$1"; }

# Each pane has its own lines: one top left corner of each kind.
[ "$(count '╔')" = 1 ] || fail "double border: $(count '╔')"
[ "$(count '┌')" = 1 ] || fail "single border: $(count '┌')"
[ "$(count '┏')" = 1 ] || fail "heavy border: $(count '┏')"

# The value of a pane can be changed and is looked up in the window when it is not set.
$TMUX set -p -t %1 pane-border-lines single || fail "set -p"
[ "$($TMUX show -p -t %1 -v pane-border-lines)" = single ] || fail "after set -p: '$($TMUX show -p -t %1 -v pane-border-lines)'"

# A value that is not a line type is refused. (tmux 3.8 checks it before it makes the pane;
# when it was added the pane was made and stayed, so this is the last check.)
err=$($TMUX new-pane -d -B nope 'sleep 100' 2>&1) && fail "-B nope: no error"
[ "$err" = "pane-border-lines unknown value: nope" ] || fail "-B nope: '$err'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
