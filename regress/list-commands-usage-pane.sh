#!/bin/sh

# The list-commands usage text of send-prefix and swap-pane names panes and
# shows -t as optional, as tmux does.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 || exit 1
for want in \
    'send-prefix [-2] [-t target-pane]' \
    'swap-pane (swapp) [-dDUZ] [-s src-pane] [-t dst-pane]'; do
	name=${want%% *}
	got=$($TMUX list-commands "$name")
	[ "$got" = "$want" ] || fail "usage is '$got', expected '$want'"
done

$TMUX kill-server 2>/dev/null
exit 0
