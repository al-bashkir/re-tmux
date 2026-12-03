#!/bin/sh

# The copy mode commands of send-keys -X parse their arguments: -- ends the
# flags so a search string may start with "-", -P does not add a paste buffer
# and -C does not set the clipboard.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 "printf 'foo -x bar\n'; cat" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line

# A search string that starts with a dash.
$TMUX send-keys -X search-forward -- -x
[ "$($TMUX display -p '#{copy_cursor_x}')" = 6 ] || fail "search: $($TMUX display -p '#{copy_cursor_x}')"

# -P: no paste buffer; -C: no clipboard but still a paste buffer.
$TMUX send-keys -X start-of-line
$TMUX send-keys -X begin-selection
$TMUX send-keys -X -N 3 cursor-right
$TMUX send-keys -X copy-selection-no-clear -P
[ -z "$($TMUX list-buffers)" ] || fail "-P: $($TMUX list-buffers)"
$TMUX send-keys -X copy-selection-no-clear -C
[ "$($TMUX list-buffers -F '#{buffer_sample}')" = foo ] || fail "-C: $($TMUX list-buffers)"
$TMUX delete-buffer
# A prefix for the buffer name is still taken as the argument.
$TMUX send-keys -X copy-selection-no-clear -P x
[ -z "$($TMUX list-buffers)" ] || fail "-P x: $($TMUX list-buffers)"
$TMUX send-keys -X copy-selection-no-clear -C -- pre
[ "$($TMUX list-buffers -F '#{buffer_name}' | cut -c1-3)" = pre ] || fail "prefix: $($TMUX list-buffers)"

$TMUX kill-server 2>/dev/null
exit 0
