#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 shows "(N results)" for a search.

# copy-mode-position-format sets the text of the position indicator in copy
# mode. The default is right aligned [scroll_position/history_size]; an empty
# format hides it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The first row of the outer pane.
row() { $TMUX2 capture-pane -p -t0 | head -1; }
# Enter copy mode again, so that the option is read when the screen is drawn.
again() { $TMUX send-keys -X cancel 2>/dev/null; $TMUX copy-mode; $TMUX send-keys -X history-top; sleep 1; }

$TMUX new -d -x40 -y10 "printf 'hello world\n'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

again
[ "$(row)" = 'hello world                        [0/0]' ] || fail "default: '$(row)'"

$TMUX send-keys -X search-forward o
sleep 1
[ "$(row)" = 'hello world       [0/0] (1 of 2 matches)' ] || fail "search: '$(row)'"

$TMUX set -wg copy-mode-position-format '#[align=right]at #{scroll_position}' || exit 1
again
[ "$(row)" = 'hello world                         at 0' ] || fail "custom: '$(row)'"

$TMUX set -wg copy-mode-position-format '' || exit 1
again
[ "$(row)" = 'hello world' ] || fail "empty: '$(row)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
