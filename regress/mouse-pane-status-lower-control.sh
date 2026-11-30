#!/bin/sh

# With pane-border-status top, two stacked panes share a border: it is the
# bottom border of the upper pane and the status line of the lower pane. A
# click on the [z] control of that status line goes to the lower pane, not to
# the upper one (window_get_active_at looks at the status lines first).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send a click, as SGR sequences, to the client that runs in the outer server.
click() { $TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"; sleep 1; }

$TMUX new -d -x40 -y12 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g pane-border-status top || exit 1
$TMUX split-window -v cat || exit 1
$TMUX2 new -d -x40 -y12 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The status line of the lower pane is the row above its first row. The click
# row is 1-based, so it is the top of the pane. [z] is in columns 35 to 37.
row=$($TMUX display -p -t:.1 '#{pane_top}')
$TMUX select-pane -t:.0 || exit 1
click 36 "$row"
[ "$($TMUX display -p '#{window_zoomed_flag}')" = 1 ] || fail "click on [z] of the lower pane did not zoom"
[ "$($TMUX display -p '#{pane_index}')" = 1 ] || fail "the lower pane is not active"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
