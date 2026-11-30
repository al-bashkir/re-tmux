#!/bin/sh

# The prompt of command-prompt is expanded when it is drawn, so it can use the
# input that is typed so far (the format prompt-input). The initial input is
# expanded when the prompt starts.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

# The name of the format of the input. tmux 3.6 has prompt-input; tmux 3.8
# renames it to prompt_input (PROMPT_INPUT=prompt_input to test /usr/bin/tmux).
PI="${PROMPT_INPUT:-prompt-input}"

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The prompt line is the last line of the outer screen.
line() { $TMUX2 capture-pane -p | tail -1; }

$TMUX new -d -x40 -y5 cat || exit 1
$TMUX2 new -d -x40 -y5 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX command-prompt -b -p "x#{$PI}y:" || exit 1
sleep 0.5
[ "$(line)" = "xy:" ] || fail "empty: $(line)"
$TMUX2 send-keys a b
sleep 0.5
[ "$(line)" = "xaby: ab" ] || fail "typed: $(line)"
$TMUX2 send-keys BSpace
sleep 0.5
[ "$(line)" = "xay: a" ] || fail "deleted: $(line)"
$TMUX2 send-keys Escape
sleep 0.5

# The initial input is a format expanded at the start.
$TMUX command-prompt -b -I 'w#{pane_width}' -p "in=#{$PI}:" || exit 1
sleep 0.5
[ "$(line)" = "in=w40: w40" ] || fail "initial: $(line)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
