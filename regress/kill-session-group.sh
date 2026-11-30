#!/bin/sh

# kill-session -g kills all the sessions in the group of the target session;
# for a session that is not in a group it kills that session only.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

sessions() { $TMUX list-sessions -F '#{session_name}' | sort | tr '\n' ' '; }

$TMUX new -d -s keep 'sleep 100' || exit 1
$TMUX new -d -s a 'sleep 100' || exit 1
$TMUX new -d -s b -t a || exit 1
$TMUX new -d -s c -t a || exit 1
$TMUX new -d -s alone 'sleep 100' || exit 1
[ "$(sessions)" = "a alone b c keep " ] || fail "start: $(sessions)"

# Without -g only the target goes.
$TMUX kill-session -t c || fail "kill-session"
[ "$(sessions)" = "a alone b keep " ] || fail "without -g: $(sessions)"

# With -g the group goes, and no other session.
$TMUX kill-session -g -t b || fail "kill-session -g"
[ "$(sessions)" = "alone keep " ] || fail "with -g: $(sessions)"

# A session that is not in a group.
$TMUX kill-session -g -t alone || fail "kill-session -g, no group"
[ "$(sessions)" = "keep " ] || fail "no group: $(sessions)"

# -a and -C come first: -g does not change them.
$TMUX new -d -s a2 'sleep 100' || exit 1
$TMUX kill-session -a -g -t keep || fail "kill-session -a -g"
[ "$(sessions)" = "keep " ] || fail "with -a -g: $(sessions)"

$TMUX kill-server 2>/dev/null
exit 0
