#!/bin/sh

# Fails on tmux 3.8 on purpose: the R key of tree mode renames the current item
# The new name or title is used as it is typed: a format in it is not expanded.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="$TEST_TMUX -Ltest2 -f/dev/null"

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
}
trap cleanup 0 1 15

fail()
{
	echo "$1" >&2
	exit 1
}

capture()
{
	$TMUX2 capture-pane -p -t out:0
}

keys()
{
	$TMUX2 send-keys -t out:0 "$@" || fail "send-keys failed"
}

stop_server $TMUX2
stop_server $TMUX
$TMUX new -d -s one -n win -x 100 -y 30 cat || exit 1
$TMUX2 new -d -s out -x 100 -y 30 "env -u TMUX $TMUX attach" || exit 1
$TMUX2 set -g status off || exit 1
wait_for_clients 1 $TMUX || fail "client did not attach"

# rename TREE-FLAG PROMPT OLD NEW FORMAT: choose the item in the tree, press R,
# type NEW over OLD and check FORMAT.
rename()
{
	$TMUX choose-tree $1 || exit 1
	wait_for_output tree-mode $TMUX display -p '#{pane_mode}' ||
		fail "no tree mode"
	keys R
	wait_for_text "($2) $3" capture || fail "no prompt '($2) $3'"
	keys C-u
	keys -l "$4"
	keys Enter
	wait_for_output "$4" $TMUX display -p "$5" || fail "$2 is not '$4'"
	keys q
	wait_for_output 0 $TMUX display -p '#{pane_in_mode}' ||
		fail "tree mode did not close"
}

rename -s 'session name' one 's #{pid} "q"' '#{session_name}'
rename -w 'window name' win "w #{pid} 'q'" '#{window_name}'

# A pane has a row of its own only in a window with two panes.
$TMUX split-window -d cat || exit 1
$TMUX select-pane -T first || exit 1
rename -N 'pane title' first 't #{pid}; $x' '#{pane_title}'

exit 0
