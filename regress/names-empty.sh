#!/bin/sh

# An empty window name or session name is allowed (tmux 5df51a06f5): the
# commands take it and the name is empty. A window that is given an empty name
# by new-window -n, new-session -n or break-pane -n keeps it (automatic-rename
# is off for it).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check $got $expected $what
check() { [ "$1" = "$2" ] || fail "$3: '$1' (wanted '$2')"; }

$TMUX new -d -x40 -y10 -s s1 -n w1 'sleep 100' || exit 1

$TMUX rename-window '' || fail "rename-window ''"
check "$($TMUX display -p '#W')" '' "rename-window"
check "$($TMUX show -wv automatic-rename)" off "automatic-rename after rename-window"

$TMUX new-window -d -n '' 'sleep 100' || fail "new-window -n ''"
check "$($TMUX list-windows -F '#I=#W' | paste -sd,)" '0=,1=' "new-window -n"
check "$($TMUX show -wv -t :1 automatic-rename)" off "automatic-rename after new-window -n"

$TMUX new-session -d -s s2 -n '' 'sleep 100' || fail "new-session -n ''"
check "$($TMUX list-windows -t s2 -F '#I=#W')" '0=' "new-session -n"

$TMUX split-window -d -t s1:1 'sleep 100' || fail "split-window"
$TMUX break-pane -d -n '' -s s1:1.1 -t s1: || fail "break-pane -n ''"
check "$($TMUX list-windows -t s1 -F '#I=#W' | paste -sd,)" '0=,1=,2=' "break-pane -n"

$TMUX rename-session -t s2 '' || fail "rename-session ''"
check "$($TMUX list-sessions -F '#S' | sort | paste -sd,)" ',s1' "rename-session"
$TMUX has-session -t s1 || fail "has-session s1"
# A second session with the same (empty) name is a duplicate.
out=$($TMUX new-session -d -s '' 'sleep 100' 2>&1) && fail "a second empty session name was taken"
check "$out" "duplicate session: " "duplicate empty session"

$TMUX kill-server 2>/dev/null
exit 0
