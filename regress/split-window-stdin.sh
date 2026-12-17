#!/bin/sh

# split-window -I makes a pane that has no command and shows what the command
# reads on its standard input: the text arrives as pane output, a line at a
# time, and the pane stays open when the input ends.
# The expected screens are the ones of tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestSWS$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null
	exit 1
}

# shows PANE TEXT...: wait until the lines of PANE that are not empty are
# the arguments, one line each.
shows()
{
	p=$1
	shift
	want=$(printf '%s\n' "$@")
	i=0
	while [ $i -lt 100 ]; do
		got=$($TMUX capture-pane -p -t "$p" | grep -v '^$')
		[ "$got" = "$want" ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	fail "pane $p shows '$got', expected '$want'"
}

$TMUX new-session -d -x 80 -y 24 'sleep 1000' || exit 1

# One line, and the new pane is the active one.
id=$(printf 'hello\n' | $TMUX split-window -I -t 0 -P -F '#{pane_id}') ||
	fail "split-window -I failed"
shows "$id" hello
[ "$($TMUX display-message -p '#{pane_id}')" = "$id" ] ||
	fail "the new pane is not the active pane"

# Two lines, and -d keeps the active pane.
id2=$(printf 'a\nb\n' | $TMUX split-window -I -d -t 0 -P -F '#{pane_id}') ||
	fail "split-window -I -d failed"
shows "$id2" a b
[ "$($TMUX display-message -p '#{pane_id}')" = "$id" ] ||
	fail "-d changed the active pane"

# The panes stay when the input has ended.
[ "$($TMUX list-panes -F '#{pane_id} #{pane_dead}' | tr '\n' ' ')" = "%0 0 $id2 0 $id 0 " ] ||
	fail "unexpected panes: $($TMUX list-panes -F '#{pane_id} #{pane_dead}' | tr '\n' ' ')"

$TMUX kill-server 2>/dev/null
exit 0
