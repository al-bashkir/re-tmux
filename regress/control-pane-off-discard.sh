#!/bin/sh

# Turning a pane off for a control client (refresh-client -A %N:off) discards
# the output queued for it. The data is dropped from the pane when the pane
# goes on producing output, so the queued blocks must not be read later.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

OUT=$(mktemp) || exit 1
trap 'rm -f "$OUT"' EXIT

$TMUX new -d -x80 -y24 cat || exit 1
# The control client reads nothing for 3 seconds. Its input ends after 6.
(sleep 6) | timeout 30 $TMUX -C attach 2>&1 | (sleep 3; cat >"$OUT") &
sleep 1
name=$($TMUX list-clients -F '#{client_name}' | head -1)
[ -n "$name" ] || fail "no control client"
pane=$($TMUX list-panes -F '#{pane_id}' | head -1)

# A pane which never stops, so queued data is much more than the pipe holds.
$TMUX respawn-pane -k 'yes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx' ||
	fail "respawn-pane"
sleep 1
$TMUX refresh-client -t "$name" -A "$pane:off" || fail "refresh-client"

wait
$TMUX has-session 2>/dev/null || fail "the server exited"
size=$(wc -c <"$OUT")
[ "$size" -lt 400000 ] || fail "$size bytes of output after the pane was turned off"

$TMUX kill-server 2>/dev/null
exit 0
