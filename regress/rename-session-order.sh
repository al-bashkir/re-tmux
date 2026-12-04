#!/bin/sh

# After rename-session the old name is gone, the new name is found and
# list-sessions keeps the name order; a refused rename (a name in use) changes
# nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check $got $expected $what
check() { [ "$1" = "$2" ] || fail "$3: '$1' (wanted '$2')"; }
names() { $TMUX list-sessions -F '#{session_name}' | paste -sd,; }

for s in b a 10; do
	$TMUX new-session -d -x40 -y10 -s "$s" 'sleep 100' || exit 1
done
check "$(names)" '10,a,b' "start"

$TMUX rename-session -t =a z || fail "rename-session a z"
check "$(names)" '10,b,z' "after rename a to z"
$TMUX has-session -t =a 2>/dev/null && fail "has-session -t =a after rename"
$TMUX has-session -t =z || fail "has-session -t =z after rename"

# A name in use is refused and nothing changes.
$TMUX rename-session -t =z b 2>/dev/null && fail "rename-session z b: not refused"
check "$(names)" '10,b,z' "after refused rename"
$TMUX has-session -t =z || fail "has-session -t =z after refused rename"

# A new session can take the old name.
$TMUX new-session -d -x40 -y10 -s a 'sleep 100' || exit 1
check "$(names)" '10,a,b,z' "new session a"

$TMUX kill-session -t =z || fail "kill-session z"
n=0
while $TMUX has-session -t =z 2>/dev/null; do
	n=$((n + 1))
	[ "$n" -gt 100 ] && fail "session z still found"
	sleep 0.1
done
check "$(names)" '10,a,b' "after kill-session z"

$TMUX kill-server 2>/dev/null
exit 0
