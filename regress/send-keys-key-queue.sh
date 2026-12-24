#!/bin/sh

# send-keys -K handles the key like a key typed in the client, and the
# command of its key binding runs at once: before the next command of the same
# command list, and in the order of the keys (tmux b6be437bab, GitHub issue
# 3476). Before, the key was added to the end of the queue of the client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
C=$($TMUX list-clients -F '#{client_name}')
[ -n "$C" ] || fail "no client"

$TMUX bind -n F5 'set -ga @log a' || exit 1
$TMUX bind -n F6 'set -ga @log b' || exit 1
$TMUX set -g @log '' || exit 1

# chk KEYS WANT: the log after the command list.
chk() {
	$TMUX set -g @log '' || exit 1
	$TMUX send-keys -K -c "$C" $1 \; set -ga @log z || fail "send-keys $1 failed"
	sleep 0.5
	got=$($TMUX show -gv @log)
	[ "$got" = "$2" ] || fail "send-keys -K $1: log '$got', want '$2'"
}

chk F5 az
chk 'F5 F6' abz
chk 'F6 F5 F6' babz
chk '-N 2 F5 F6' ababz

# A key sent to the client that has no binding goes to the pane.
$TMUX respawn-pane -k cat || exit 1
sleep 0.5
$TMUX send-keys -K -c "$C" q Up C-a Enter || fail "send-keys to the pane failed"
sleep 0.5
got=$($TMUX capture-pane -p | sed -n 1p)
[ "$got" = 'q^[[A^A' ] || fail "send-keys -K: the pane has '$got', want 'q^[[A^A'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
