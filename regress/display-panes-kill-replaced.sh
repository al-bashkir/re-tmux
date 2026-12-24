#!/bin/sh

# display-panes -k kills its pane when the mode ends, also when a new mode ends
# it: the commands that go on with the pane (copy-mode, the output of
# run-shell) then do nothing more. The server runs with freed memory filled, so
# a use of a killed pane shows. Fails on tmux 3.8 on purpose: it uses the pane
# after it has killed it.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
. ./regress-common.inc
trap 'stop_server $TMUX' EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

MALLOC_PERTURB_=85 $TMUX new-session -d -s s -x 80 -y 24 'exec cat' || exit 1
keep=$($TMUX display -p '#{pane_id}')

new_pane()
{
	$TMUX split-window -d -P -F '#{pane_id}' 'exec cat'
}

check_gone()
{
	wait_for_output "$keep" $TMUX list-panes -t s -F '#{pane_id}' ||
	    fail "$1: the pane was not killed"
}

# In one command line.
pane=$(new_pane) || exit 1
$TMUX display-panes -k -d 0 -t "$pane" \; copy-mode -u -t "$pane" ||
    fail "display-panes -k then copy-mode failed"
check_gone copy-mode

pane=$(new_pane) || exit 1
$TMUX display-panes -k -d 0 -t "$pane" || fail "display-panes failed"
wait_for_output panes-mode $TMUX display -p -t "$pane" '#{pane_mode}' ||
    fail "no display-panes mode"
$TMUX run-shell -t "$pane" 'echo hello' || fail "run-shell failed"
check_gone run-shell

$TMUX has -t s || fail "the server is gone"

exit 0
