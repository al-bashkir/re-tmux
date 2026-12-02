#!/bin/sh

# new-pane -C with -O makes a modal pane that closes when the mouse is clicked
# outside it (tmux 8bf2a4e807). A click inside it does not close it, and a modal
# pane without -C (or -C without -O) is not closed by a click.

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
panes() { $TMUX list-panes | wc -l | tr -d ' '; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The pane is at columns 10 to 21, rows 3 to 6 (1-based columns and rows here).
NEWPANE="new-pane -d -x 10 -y 3 -X 10 -Y 3"

# A modal pane with -C: a click inside keeps it, a click outside closes it.
$TMUX $NEWPANE -O -C cat || fail "new-pane -O -C"
[ "$(panes)" = 2 ] || fail "panes after new-pane -O -C: $(panes)"
click 15 5
[ "$(panes)" = 2 ] || fail "click inside closed the pane: $(panes)"
click 35 9
[ "$(panes)" = 1 ] || fail "click outside did not close the pane: $(panes)"

# Without -C a click outside does not close it.
$TMUX $NEWPANE -O cat || fail "new-pane -O"
click 35 9
[ "$(panes)" = 2 ] || fail "click outside closed a pane without -C: $(panes)"
$TMUX kill-pane -a -t %0 || fail "kill-pane"

# -C without -O does nothing.
$TMUX $NEWPANE -C cat || fail "new-pane -C"
[ "$(panes)" = 2 ] || fail "panes after new-pane -C: $(panes)"
click 35 9
[ "$(panes)" = 2 ] || fail "click closed a pane without -O: $(panes)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
