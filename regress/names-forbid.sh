#!/bin/sh

# A window name or a session name with : or ., or an empty one, is refused by
# the commands with an error that names it, and nothing is changed; a name with
# a control character is refused too. (tmux 3.7 64e83caf04; /usr/bin/tmux 3.8
# allows : and . with later commits, see deferred-tests.md.)

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# refused WHAT ERROR COMMAND...: the command fails with ERROR.
refused() {
	what=$1 want=$2
	shift 2
	out=$($TMUX "$@" 2>&1) && fail "$what: not refused"
	[ "$out" = "$want" ] || fail "$what: error '$out' (wanted '$want')"
}

$TMUX new -d -x40 -y10 -s s1 -n w1 'sleep 100' || exit 1

refused "rename-window a:b" "invalid window name: a:b" rename-window 'a:b'
refused "rename-window a.b" "invalid window name: a.b" rename-window 'a.b'
refused "rename-window empty" "invalid window name: " rename-window ''
refused "new-window -n a:b" "invalid window name: a:b" new-window -d -n 'a:b' 'sleep 100'
refused "new-window -n empty" "invalid window name: " new-window -d -n '' 'sleep 100'
refused "new-session -n a.b" "invalid window name: a.b" new-session -d -s n1 -n 'a.b' 'sleep 100'
refused "rename-session a:b" "invalid session name: a:b" rename-session 'a:b'
refused "rename-session a.b" "invalid session name: a.b" rename-session 'a.b'
refused "rename-session empty" "invalid session name: " rename-session ''
refused "new-session -s a:b" "invalid session name: a:b" new-session -d -s 'a:b' 'sleep 100'
refused "new-session -s a.b" "invalid session name: a.b" new-session -d -s 'a.b' 'sleep 100'
$TMUX rename-window "$(printf 'a\tb')" 2>/dev/null && fail "rename-window with a tab: not refused"

# Nothing was made or changed.
[ "$($TMUX list-windows -F '#W')" = w1 ] || fail "windows: $($TMUX list-windows -F '#W' | paste -sd,)"
[ "$($TMUX list-sessions -F '#S')" = s1 ] || fail "sessions: $($TMUX list-sessions -F '#S' | paste -sd,)"

# break-pane -n takes the same names.
$TMUX split-window -d 'sleep 100' || fail "split-window"
refused "break-pane -n a:b" "invalid window name: a:b" break-pane -d -n 'a:b' -s :.1
[ "$($TMUX list-panes | wc -l)" -eq 2 ] || fail "break-pane changed the panes"
$TMUX break-pane -d -n 'b#c' -s :.1 || fail "break-pane -n b#c"
[ "$($TMUX list-windows -F '#W' | paste -sd,)" = 'w1,b#c' ] || fail "break-pane -n: $($TMUX list-windows -F '#W' | paste -sd,)"
$TMUX split-window -d 'sleep 100' || fail "split-window"
$TMUX break-pane -d -s :0.1 || fail "break-pane with no name"
[ "$($TMUX list-windows | wc -l)" -eq 3 ] || fail "break-pane with no name: $($TMUX list-windows | wc -l) windows"

$TMUX kill-server 2>/dev/null
exit 0
