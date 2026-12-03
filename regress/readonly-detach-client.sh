#!/bin/sh

# A read-only client can detach only itself: detach-client with -a, with -s or
# with the name of another client is refused. Without the check a user who
# can only look could detach all the other clients.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
clients() { $TMUX list-clients -F '#{client_name}' | wc -l | tr -d ' '; }
key() { $TMUX2 send-keys -t b "$1"; sleep 1; }

$TMUX new -d -x80 -y24 -s main 'sleep 100' || exit 1
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
A=$($TMUX list-clients -F '#{client_name}')
$TMUX2 new -d -x80 -y24 -s b "env TERM=xterm-256color $TMUX attach -r" || exit 1
sleep 1
[ "$(clients)" = 2 ] || fail "two clients wanted, got $(clients)"
[ "$($TMUX list-clients -F '#{client_readonly}' | sort | tr -d '\n')" = 01 ] || fail "one client must be read-only"

$TMUX bind -n C-x detach-client -a || exit 1
$TMUX bind -n C-y detach-client -t "$A" || exit 1
$TMUX bind -n C-w detach-client -s main || exit 1
$TMUX bind -n C-u detach-client || exit 1

key C-x
[ "$(clients)" = 2 ] || fail "detach-client -a from a read-only client"
key C-y
[ "$(clients)" = 2 ] || fail "detach-client -t from a read-only client"
key C-w
[ "$(clients)" = 2 ] || fail "detach-client -s from a read-only client"

# It can detach itself.
key C-u
[ "$(clients)" = 1 ] || fail "a read-only client could not detach itself"
[ "$($TMUX list-clients -F '#{client_name}')" = "$A" ] || fail "the wrong client is left"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
