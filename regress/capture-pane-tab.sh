#!/bin/sh

# A tab written to empty cells is kept as a tab by capture-pane and by copying
# in copy mode, instead of being turned into spaces.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 "printf 'a\\tb\\n\\tc\\nx\\ty z\\na\\t\\tb\\n'; cat" || exit 1
sleep 1

want=$(printf 'a\tb\n\tc\nx\ty z\na\t\tb')
got=$($TMUX capturep -p | head -4)
[ "$got" = "$want" ] || { echo "capture-pane: $got"; exit 1; }

# Copy the first line (it must still hold the tab) and read it back.
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top
$TMUX send-keys -X copy-line
got=$($TMUX showb)
[ "$got" = "$(printf 'a\tb')" ] || { echo "copy-line: $got"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
