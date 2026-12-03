#!/bin/sh

# default-client-command is the command that a client without a command runs.
# The default is new-session; a command that does not parse is refused.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d || exit 1

[ "$($TMUX show -gv default-client-command)" = "new-session" ] || \
	fail "default: $($TMUX show -gv default-client-command)"

$TMUX set -g default-client-command 'display-message -p one ; display-message -p two' || exit 1
[ "$($TMUX show -gv default-client-command)" = "display-message -p one ; display-message -p two" ] || \
	fail "set: $($TMUX show -gv default-client-command)"
[ "$($TMUX </dev/null 2>&1)" = "one
two" ] || fail "run: $($TMUX </dev/null 2>&1)"

# A command that does not parse is refused and the old value stays.
$TMUX set -g default-client-command 'no-such-command' 2>/dev/null && fail "bad command accepted"
[ "$($TMUX show -gv default-client-command)" = "display-message -p one ; display-message -p two" ] || \
	fail "kept: $($TMUX show -gv default-client-command)"

$TMUX set -gu default-client-command || exit 1
[ "$($TMUX show -gv default-client-command)" = "new-session" ] || \
	fail "unset: $($TMUX show -gv default-client-command)"

$TMUX kill-server 2>/dev/null
exit 0
