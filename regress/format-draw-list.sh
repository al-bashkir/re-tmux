#!/bin/sh

# Fails on tmux 3.8 on purpose: text of lists with no alignment or no items was lost.

# The status line draws a list that has no alignment, and the text after an
# empty list.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc
$TMUX kill-server 2>/dev/null
# The outer server shows what the client of the inner one draws.
OUTER="$TEST_TMUX -f/dev/null -Ltest2"
$OUTER kill-server 2>/dev/null

cleanup() { $OUTER kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; }
fail() { echo "$1"; cleanup; exit 1; }

line() { $OUTER capture-pane -p -t0 | tail -1; }
line_is() { [ "$(line)" = "$1" ]; }

check()
{
	$TMUX set -g 'status-format[0]' "$1" || exit 1
	wait_until line_is "$2" || fail "$1: '$(line)', expected '$2'"
}

$TMUX new-session -d -s s -x40 -y10 'exec sleep 100' || exit 1
$OUTER new -d -x40 -y10 "$TMUX attach" || exit 1
wait_for_clients 1 $TMUX || fail "no client"

# A list with no alignment is part of the left.
check 'a#[list=on]bb#[nolist]c' 'abbc'
# Text after an empty list stays.
check 'a#[list=on]#[nolist]cd' 'acd'
check '#[align=left]ab#[list=on]#[nolist]cd#[align=right]ef' \
    'abcd                                  ef'
check '#[align=centre]ab#[list=on]#[nolist]cd' \
    '                  abcd'
check '#[align=right]ab#[list=on]#[nolist]cd' \
    '                                    abcd'

# The ranges of the text after an empty list move with it.
$TMUX set -g mouse on || exit 1
$TMUX bind -n MouseDown1Status set -gF @hit '#{mouse_status_range}' || exit 1
check 'ab#[list=on]#[nolist]#[range=user|x]cd#[norange]ef' 'abcdef'
$OUTER send-keys -t0 -l "$(printf '\033[<0;3;10M\033[<0;3;10m')" || exit 1
hit() { [ "$($TMUX show-options -gqv @hit)" = x ]; }
wait_until hit || fail "range: '$($TMUX show-options -gqv @hit)'"

cleanup
exit 0
