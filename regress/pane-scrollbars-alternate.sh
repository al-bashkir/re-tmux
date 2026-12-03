#!/bin/sh

# A pane does not show a scrollbar, and so does not reserve a column for it,
# while it is in the alternate screen.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
width() { $TMUX display -p -t "$1" '#{pane_width}'; }

$TMUX new -d -x40 -y10 -n main cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
$TMUX new-window -d -n alt "printf '\\033[?1049h'; sleep 2; printf '\\033[?1049l'; cat" || exit 1
sleep 1
[ "$(width main)" = 39 ] || fail "normal screen: $(width main)"
[ "$(width alt)" = 40 ] || fail "alternate screen: $(width alt)"

# Leaving the alternate screen brings the scrollbar back.
sleep 2
[ "$(width alt)" = 39 ] || fail "left alternate screen: $(width alt)"

$TMUX kill-server 2>/dev/null
exit 0
