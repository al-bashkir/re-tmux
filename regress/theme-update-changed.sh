#!/bin/sh

# A pane that subscribes to theme updates (mode 2031) gets nothing at once, and
# gets one report for each real change of the theme, not for a change of the
# window-style that leaves the theme as it is.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }
size() { wc -c <"$OUT" | tr -d ' '; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g window-style bg=white || exit 1
$TMUX new-window -d "stty raw -echo; printf '\033[?2031h'; cat >$OUT" || exit 1
sleep 1
[ "$(size)" = 0 ] || fail "report at once: $(size) bytes"

# The theme changes from light to dark: one report.
$TMUX set -g window-style bg=black || exit 1
sleep 1
[ "$(size)" = 9 ] || fail "after the change: $(size) bytes"

# Another dark colour is the same theme: no report.
$TMUX set -g window-style bg=colour16 || exit 1
sleep 1
[ "$(size)" = 9 ] || fail "same theme: $(size) bytes"

$TMUX set -g window-style bg=white || exit 1
sleep 1
[ "$(size)" = 18 ] || fail "back to light: $(size) bytes"

exit 0
