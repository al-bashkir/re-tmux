#!/bin/sh

# A pane in the alternate screen has no scrollbar also while it is in copy
# mode (the screen of the mode is not the alternate screen).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
width() { $TMUX display -p -t "$1" '#{pane_width}'; }

$TMUX new -d -x40 -y10 -n alt "printf '\\033[?1049h'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
sleep 1
[ "$(width alt)" = 40 ] || fail "alternate screen: $(width alt)"
$TMUX copy-mode -t alt || exit 1
sleep 0.5
[ "$(width alt)" = 40 ] || fail "copy mode: $(width alt)"

$TMUX kill-server 2>/dev/null
exit 0
