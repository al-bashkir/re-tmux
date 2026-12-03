#!/bin/sh

# A # in a window name, a session name or a pane title set by a command is
# kept (it is only changed in a name or title from an escape sequence, see
# names-hash-untrusted.sh).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check $got $expected $what
check() { [ "$1" = "$2" ] || fail "$3: '$1' (wanted '$2')"; }

$TMUX new -d -x40 -y10 -s s1 -n w1 'sleep 100' || exit 1

$TMUX rename-window 'a#b' || exit 1
check "$($TMUX display -p '#W')" 'a#b' "rename-window"
$TMUX new-window -d -n 'n#m' 'sleep 100' || exit 1
check "$($TMUX list-windows -F '#W' | tail -n 1)" 'n#m' "new-window -n"
$TMUX rename-session 'x#y' || exit 1
check "$($TMUX display -p '#S')" 'x#y' "rename-session"
$TMUX new-session -d -s 'p#q' 'sleep 100' || exit 1
check "$($TMUX list-sessions -F '#S' | sort | paste -sd,)" 'p#q,x#y' "new-session -s"
$TMUX new-session -d -s 'r' -n 'w#x' 'sleep 100' || exit 1
check "$($TMUX list-windows -t r -F '#W')" 'w#x' "new-session -n"
$TMUX select-pane -t 'x#y:' -T 't#t' || exit 1
check "$($TMUX display -p -t 'x#y:' '#{pane_title}')" 't#t' "select-pane -T"

$TMUX kill-server 2>/dev/null
exit 0
