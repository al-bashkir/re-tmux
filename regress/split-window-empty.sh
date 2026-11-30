#!/bin/sh

# split-window and new-pane -E make an empty pane (no process), as -I and an
# empty command do. A command with -E or -I is an error.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1

# tty ID: the tty of a pane, empty for an empty pane.
tty() { $TMUX display -p -t "$1" '#{pane_tty}'; }

for cmd in "split-window -E" "new-pane -E" "split-window -E ''" "split-window ''"; do
	name=${cmd%% *}
	rest=${cmd#* }
	id=$(eval "$TMUX $name -d -P -F '#{pane_id}' $rest") || fail "$cmd"
	[ -z "$(tty "$id")" ] || fail "$cmd has a tty: $(tty "$id")"
done
[ "$($TMUX list-panes | wc -l)" -eq 5 ] || fail "panes: $($TMUX list-panes | wc -l)"

# A pane with a process has a tty.
id=$($TMUX split-window -d -P -F '#{pane_id}' 'sleep 100') || fail "split-window"
[ -n "$(tty "$id")" ] || fail "split-window has no tty"

# A command with -E or -I is an error, and no pane is made.
for flag in -E -I; do
	out=$($TMUX split-window -d $flag 'sleep 100' 2>&1) && fail "split-window $flag with a command"
	[ "$out" = "command cannot be given for empty pane" ] || fail "split-window $flag: '$out'"
	out=$($TMUX new-pane -d $flag 'sleep 100' 2>&1) && fail "new-pane $flag with a command"
	[ "$out" = "command cannot be given for empty pane" ] || fail "new-pane $flag: '$out'"
done
[ "$($TMUX list-panes | wc -l)" -eq 6 ] || fail "panes after the errors: $($TMUX list-panes | wc -l)"

$TMUX kill-server 2>/dev/null
exit 0
