#!/bin/sh

# copy-mode -s from a pane that is wider than the pane of the mode copies the
# lines of the source and moves the cursor with the new width: the cursor and
# the screen of the mode must follow the wrapped line.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s test -x40 -y10 'printf "\033[H\033[2J"; printf "aaaaaaaaaabbbbbbbbbbccccccccccdddddddddd\r\nxyz"; cat' || exit 1
$TMUX neww -d -t test:1 cat || exit 1
$TMUX split-window -d -h -l 12 -t test:1 cat || exit 1
sleep 1
$TMUX copy-mode -s test:0.0 -t test:1.1 || exit 1
[ "$($TMUX display -p -t test:1.1 '#{pane_in_mode}')" = 1 ] || exit 1

# The line of 40 columns is four lines of 12 columns: three are history.
got=$($TMUX display -p -t test:1.1 'w=#{pane_width} x=#{copy_cursor_x} y=#{copy_cursor_y} o=#{scroll_position} l=#{copy_position_limit}')
[ "$got" = "w=12 x=3 y=1 o=0 l=3" ] || { echo "formats: $got"; exit 1; }
got=$($TMUX capture-pane -p -M -t test:1.1 | head -2 | tr '\n' ' ')
[ "$got" = "dddd xyz " ] || { echo "screen: $got"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
