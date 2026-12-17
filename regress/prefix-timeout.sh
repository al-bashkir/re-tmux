#!/bin/sh

# prefix-timeout: a key that comes after the timeout in the prefix table is not
# looked up there. The client goes back to the root table and the key is sent
# to the pane. A key that comes in time runs its binding.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX set -g prefix-timeout 400 || exit 1
$TMUX bind x set -g @hit yes || exit 1

$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

table() { $TMUX list-clients -F '#{client_key_table}'; }

[ "$(table)" = root ] || fail "table '$(table)' at the start, expected root"

# In time: the binding runs and the client is back in the root table.
$TMUX2 send-keys C-b
sleep 0.2
[ "$(table)" = prefix ] || fail "table '$(table)' after the prefix, expected prefix"
$TMUX2 send-keys x
sleep 0.5
[ "$($TMUX show -gv @hit)" = yes ] || fail "binding did not run in time"
[ "$(table)" = root ] || fail "table '$(table)' after the binding, expected root"

# Too late: the binding does not run and the table is root again.
$TMUX set -gu @hit || exit 1
$TMUX2 send-keys C-b
sleep 1
$TMUX2 send-keys x
sleep 0.5
[ -z "$($TMUX show -gv @hit)" ] || fail "binding ran after the timeout"
[ "$(table)" = root ] || fail "table '$(table)' after the timeout, expected root"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
