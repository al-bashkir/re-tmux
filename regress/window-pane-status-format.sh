#!/bin/sh

# The second status line lists the panes with the formats window-pane-status-format
# (other panes) and window-pane-current-status-format (the current pane).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s main "sleep 100" || exit 1
$TMUX split-window -d "sleep 100" || exit 1
$TMUX select-pane -t 0 -T first || exit 1
$TMUX select-pane -t 1 -T second || exit 1
$TMUX set -g status 2 || exit 1

DEFAULT='#P:[#T]#{?pane_flags,#{pane_flags}, }'
[ "$($TMUX show-options -gv window-pane-status-format)" = "$DEFAULT" ] ||
	fail "window-pane-status-format default is wrong"
[ "$($TMUX show-options -gv window-pane-current-status-format)" = "$DEFAULT" ] ||
	fail "window-pane-current-status-format default is wrong"

$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The default second status line shows each pane with its title and flags.
line=$($TMUX2 capture-pane -p -t a | tail -n 1)
[ "$line" = "    P: 0:[first]* 1:[second]" ] || fail "default second line is '$line'"

# Both formats can be changed.
$TMUX set -g window-pane-status-format '<#P:#T>' || exit 1
$TMUX set -g window-pane-current-status-format '[#P:#T]' || exit 1
sleep 0.5
line=$($TMUX2 capture-pane -p -t a | tail -n 1)
[ "$line" = "    P: [0:first] <1:second>" ] || fail "changed second line is '$line'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
