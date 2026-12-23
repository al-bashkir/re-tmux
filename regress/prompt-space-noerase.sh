#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 draws the cell under the cursor of the prompt with an erase.

# A prompt sends the terminal a real space, with the colours of the prompt, for
# the cell at the cursor after the input: a terminal that draws its cursor in the
# foreground colour of the cell then shows it right. In the grid of the outer
# terminal, an erased cell has the default foreground.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
trap '$TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null' EXIT

fail() { echo "$1"; exit 1; }

$TMUX new-session -d -x40 -y10 'sleep 60' || exit 1
$TMUX set -g status-keys emacs || exit 1
$TMUX2 new-session -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
wait_for_clients 1 $TMUX || fail "no client"
$TMUX2 set -g status off || exit 1

# cell COLUMN: the dump of a cell of the last line of the outer terminal.
cell() {
	$TMUX2 capture-pane -p -R | grep "C 9,$1 "
}

# The foreground of a cell.
fg() {
	cell "$1" | sed 's/.* fg=\([^ ]*\) .*/\1/'
}

$TMUX command-prompt -b -p 'p' -I 'ab' || exit 1
wait_for_text 'p ab' $TMUX2 capture-pane -p || fail "no prompt"
# "p ab": the cursor is in column 4, column 3 has the last character.
[ -n "$(fg 3)" ] || fail "no cell of the prompt"
[ "$(fg 4)" = "$(fg 3)" ] || fail "the cell at the cursor was erased: $(cell 4)"
exit 0
