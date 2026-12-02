#!/bin/sh

# In the template of a command, %% is for single quotes and escapes a single quote
# (tmux a177d0f590), %%% and %1% are for double quotes and escape " \ $ ; and ~, and
# %1 is left as it is.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
# The keys of the test reach the client of the inner server through this one.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# check INPUT TEMPLATE EXPECTED: answer the prompt with INPUT.
check()
{
	$TMUX set -g @r none
	$TMUX command-prompt -b -I "$1" "$2" || fail "command-prompt: $2"
	sleep 0.5
	$TMUX2 send-keys Enter
	sleep 0.5
	[ "$($TMUX show -gv @r)" = "$3" ] ||
		fail "$2 with '$1': '$($TMUX show -gv @r)', expected '$3'"
}

check "it's" "set -g @r '%%'" "it's"
check "a'b'c" "set -g @r 'x%%y'" "xa'b'cy"
check "it's" "set -g @r \"%1%\"" "it's"
check 'a"b$c;d' "set -g @r \"%%%\"" 'a"b$c;d'
check 'a"b$c;d' "set -g @r \"%1%\"" 'a"b$c;d'
check 'plain' "set -g @r '%%'" "plain"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
