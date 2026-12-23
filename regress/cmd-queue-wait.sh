#!/bin/sh
# Fails on tmux 3.8 on purpose: there a waiting binding holds all the later keys of its client

# A key binding of an attached client that waits for run-shell or if-shell holds
# only its own commands. The other bindings and the prompts go on.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d /tmp/tmux-regress.XXXXXX) || exit 1
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"
. ./regress-common.inc

cleanup()
{
	stop_server $TMUX
	stop_server $TMUX2
	rm -rf "$TMP"
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

# The binding key waits for the channel, then adds its letter to @order.
hold()
{
	$TMUX bind -n "$1" run-shell "$TMUX wait-for $2" '\;' set -ag @order "$3" \
	    || exit 1
}

# The order of the letters so far.
order()
{
	wait_for_output "$1" $TMUX show -gv @order || fail "$2: order is not $1"
}

runs_are()
{
	[ "$(wc -l <"$TMP/runs")" -eq "$1" ]
}

keys()
{
	$TMUX2 send-keys -t out:0 "$@" || fail "send-keys failed"
}

reset()
{
	$TMUX set -g @order '' || exit 1
}

$TMUX new-session -d -s host -x 80 -y 24 cat || exit 1
$TMUX2 new-session -d -s out -x 80 -y 24 "$TMUX attach -t host" || exit 1
wait_for_clients 1 $TMUX || fail "client did not attach"
$TMUX bind -n F9 set -ag @order Z || exit 1

# Two bindings that wait end in the order of their waits, and others run.
reset
hold F1 one A
hold F2 two B
keys F1 F2 F9
order Z "two waits"
$TMUX wait-for -S two
order ZB "second wait first"
$TMUX wait-for -S one
order ZBA "first wait last"

# A branch of if-shell runs before the rest of its binding.
reset
$TMUX bind -n F1 if-shell "$TMUX wait-for three" 'set -ag @order I' '\;' \
    set -ag @order A || exit 1
keys F1 F9
order Z "if-shell"
$TMUX wait-for -S three
order ZIA "if-shell branch"

# The keys of a prompt that another binding opens go to the prompt.
reset
hold F1 four A
$TMUX bind -n F2 command-prompt 'set -ag @order %%' || exit 1
keys F1 F2 P Enter
order P "command-prompt"
$TMUX wait-for -S four
order PA "after command-prompt"

# The same for confirm-before.
reset
hold F1 five A
$TMUX bind -n F2 confirm-before 'set -ag @order Y' || exit 1
keys F1 F2 y
order Y "confirm-before"
$TMUX wait-for -S five
order YA "after confirm-before"

# The tagged commands of tree mode are one run: the second one waits for the
# first one.
reset
$TMUX new-window -d -t host:1 cat || exit 1
$TMUX choose-tree -t host:0 -w -N || exit 1
wait_for_output tree-mode $TMUX display -p -t host:0 '#{pane_mode}' ||
    fail "tree did not open"
keys t t
keys :
wait_for_text '(2 tagged)' $TMUX2 capture-pane -p -t out:0 ||
    fail "two windows are not tagged"
keys -l "run-shell 'echo >>$TMP/runs; $TMUX wait-for six' ; set -ag @order T"
keys Enter F9
order Z "tagged commands"
wait_until test -s "$TMP/runs" || fail "no tagged command ran"
sleep 0.3
[ "$(wc -l <"$TMP/runs")" -eq 1 ] || fail "both tagged commands run at once"
$TMUX wait-for -S six
order ZT "first tagged command"
wait_until runs_are 2 || fail "the second tagged command did not run"
$TMUX wait-for -S six
order ZTT "second tagged command"

exit 0
