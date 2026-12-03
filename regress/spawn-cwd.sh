#!/bin/sh

# The working directory of a new pane is set before the fork (so that
# pane_current_path is right at once) and the server goes back to its own
# directory: a pane in a directory that does not exist falls back to home, and
# the server stays where it was.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

D=$(mktemp -d)
H=$(mktemp -d)
trap "rm -rf $D $H" 0 1 15

cd "$D" || exit 1
HOME=$H $TMUX new -d -x40 -y10 'sleep 100' || exit 1
pid=$($TMUX display -p '#{pid}')
here=$(readlink /proc/$pid/cwd)

$TMUX new-window -d -c / 'sleep 100' || fail "new-window /"
$TMUX new-window -d -c /nonexistent/dir 'sleep 100' || fail "new-window nonexistent"
sleep 1
[ "$(readlink /proc/$pid/cwd)" = "$here" ] || fail "server cwd moved: $(readlink /proc/$pid/cwd), was $here"
[ "$($TMUX display -p -t:1 '#{pane_current_path}')" = / ] || fail "path /: $($TMUX display -p -t:1 '#{pane_current_path}')"
want=$(readlink -f $H)
[ "$($TMUX display -p -t:2 '#{pane_current_path}')" = "$want" ] || fail "fallback to home: $($TMUX display -p -t:2 '#{pane_current_path}'), want $want"

$TMUX kill-server 2>/dev/null
exit 0
