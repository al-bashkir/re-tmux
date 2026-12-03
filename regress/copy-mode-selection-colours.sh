#!/bin/sh

# A selection in copy mode keeps the colour of a cell for each colour that is
# default in mode-style.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The text before "red text" on the first line of the outer screen.
before() { $TMUX2 capture-pane -pe | head -1 | sed -e 's/red text.*//' | cat -v; }

# Red text on the default background; the selection has a blue background and
# the default foreground.
$TMUX new -d -x20 -y5 "printf '\\033[31mred text\\033[0m\\n'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mode-style 'bg=blue' || exit 1
$TMUX2 new -d -x20 -y5 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
$TMUX send-keys -X start-of-line || exit 1
$TMUX send-keys -X select-line || exit 1
sleep 0.5
case "$(before)" in
*'[31m'*) ;;
*) fail "foreground lost: $(before)" ;;
esac
case "$(before)" in
*'[44m'*) ;;
*) fail "no blue background: $(before)" ;;
esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
