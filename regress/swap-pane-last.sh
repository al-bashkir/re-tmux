#!/bin/sh
# Fails on tmux 3.8 on purpose: a modal pane gives the focus back to a pane that was swapped away.

# A pane that swap-pane moves to another window is not a last pane of the
# window that it left, and a modal pane does not give the focus back to it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
trap '$TMUX kill-server 2>/dev/null' 0
trap 'exit 1' 1 2 15

fail()
{
	echo "$*" >&2
	exit 1
}

run()
{
	$TMUX "$@" || fail "failed: $*"
}

# windows: two windows with the panes a b c and d e; a is active after c and b,
# d is active after e.
windows()
{
	$TMUX kill-window -a -t :0 2>/dev/null
	$TMUX kill-pane -a -t :0.0 2>/dev/null
	a=$(run display -p -t :0.0 '#{pane_id}') || exit 1
	b=$(run split-window -dPF '#{pane_id}' -t $a) || exit 1
	c=$(run split-window -dPF '#{pane_id}' -t $b) || exit 1
	d=$(run new-window -dPF '#{pane_id}' -t :1) || exit 1
	e=$(run split-window -dPF '#{pane_id}' -t $d) || exit 1
	run select-pane -t $c
	run select-pane -t $b
	run select-pane -t $a
	run select-pane -t $e
	run select-pane -t $d
}

# last WINDOW PANE LABEL: the last pane of the window.
last()
{
	got=$(run list-panes -t "$1" -f '#{pane_last}' -F '#{pane_id}') || exit 1
	[ "$got" = "$2" ] || fail "$3: last pane of $1 is '$got', expected '$2'"
}

run new-session -d -x 80 -y 24

# The active panes of both windows are swapped.
for flag in '' -d; do
	windows
	run swap-pane $flag -s $a -t $d
	last :0 $b "swap-pane $flag"
	last :1 $e "swap-pane $flag"
done

# The pane that the modal pane took the focus from is swapped away.
windows
run select-pane -t $b
run select-pane -t $a
m=$(run new-pane -OPF '#{pane_id}' -t :0 -x 10 -y 4) || exit 1
run swap-pane -d -s $a -t $e
run kill-pane -t $m
got=$(run display -p -t :0 '#{pane_id}') || exit 1
[ "$got" = $b ] || fail "modal: active pane is '$got', expected '$b'"

# It is forgotten also when it comes back before the modal pane goes.
windows
run select-pane -t $b
run select-pane -t $a
m=$(run new-pane -OPF '#{pane_id}' -t :0 -x 10 -y 4) || exit 1
run swap-pane -d -s $a -t $e
run swap-pane -d -s $a -t $e
run kill-pane -t $m
got=$(run display -p -t :0 '#{pane_id}') || exit 1
[ "$got" = $b ] || fail "modal, back: active pane is '$got', expected '$b'"

exit 0
