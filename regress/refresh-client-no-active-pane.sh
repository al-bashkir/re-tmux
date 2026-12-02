#!/bin/sh

# The client flag active-pane is gone (tmux 1ce000062a): refresh-client -f
# active-pane sets nothing and the flag is not listed, while other flags in the
# same list still work.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -s one cat || exit 1

(echo "refresh-client -f active-pane,ignore-size"; sleep 3) |
	$TMUX -C attach -t one >/dev/null 2>&1 &
sleep 1
flags=$($TMUX list-clients -F '#{client_flags}')
echo "$flags" | grep -q ignore-size || { echo "ignore-size not set: $flags"; $TMUX kill-server; exit 1; }
echo "$flags" | grep -q active-pane && { echo "active-pane listed: $flags"; $TMUX kill-server; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
