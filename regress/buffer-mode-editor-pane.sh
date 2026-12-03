#!/bin/sh

# The editor of buffer mode (e) runs in a floating pane of the window, not in
# a popup (tmux d04b1ffca5). While it runs, the mode says it is waiting for
# the editor and ignores keys except q, Escape and C-c. When the editor exits
# with status 0 the buffer takes the new text; if the mode has ended by then,
# or the editor fails, the buffer is not changed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

panes() { $TMUX list-panes -F '#{pane_id}:#{pane_floating_flag}' | tr '\n' ' '; }

$TMUX new -d -x80 -y30 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x80 -y30 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The editor waits, then changes the file ($0 is the file of the buffer).
$TMUX set -g editor "sh -c 'sleep 4; sed -i s/abc/xyz/ \"\$0\"'" || exit 1

# 1. A normal edit.
$TMUX set-buffer -b one abcdef || exit 1
$TMUX choose-buffer || exit 1
sleep 1
$TMUX2 send-keys e || exit 1
sleep 1
[ "$(panes)" = '%0:0 %1:1 ' ] || fail "no floating pane for the editor: $(panes)"
# Move the pane of the editor out of the way to see the message of the mode.
$TMUX resize-pane -t %1 -x 20 -y 5 || fail "resize-pane"
$TMUX move-pane -t %1 -P bottom-right || fail "move-pane"
sleep 1
$TMUX2 capture-pane -p | grep -q 'WAITING FOR EDITOR (PID [0-9]*)' || fail "no waiting message"
sleep 4
[ "$(panes)" = '%0:0 ' ] || fail "pane of the editor not closed: $(panes)"
[ "$($TMUX show-buffer -b one)" = xyzdef ] || fail "buffer not changed: $($TMUX show-buffer -b one)"
[ "$($TMUX display -p '#{pane_mode}')" = buffer-mode ] || fail "mode ended"
$TMUX2 capture-pane -p | grep -q 'WAITING FOR EDITOR' && fail "waiting message left"
$TMUX send-keys -t %0 q
sleep 1

# 2. The mode ends while the editor runs: the editor goes on, the buffer stays.
$TMUX set-buffer -b one abcdef || exit 1
$TMUX choose-buffer || exit 1
sleep 1
$TMUX2 send-keys e || exit 1
sleep 1
[ "$(panes)" = '%0:0 %2:1 ' ] || fail "no floating pane for the second editor: $(panes)"
$TMUX send-keys -t %0 q
sleep 0.5
[ "$($TMUX display -p -t %0 '#{pane_in_mode}')" = 0 ] || fail "q did not end the mode"
sleep 4
[ "$(panes)" = '%0:0 ' ] || fail "second pane of the editor not closed: $(panes)"
[ "$($TMUX show-buffer -b one)" = abcdef ] || fail "buffer changed after the mode ended"

# 3. An editor that fails leaves the buffer.
$TMUX set -g editor false || exit 1
$TMUX choose-buffer || exit 1
sleep 1
$TMUX2 send-keys e || exit 1
sleep 2
[ "$(panes)" = '%0:0 ' ] || fail "failed editor: $(panes)"
[ "$($TMUX show-buffer -b one)" = abcdef ] || fail "buffer changed by a failed editor"
[ "$($TMUX display -p -t %0 '#{pane_mode}')" = buffer-mode ] || fail "mode ended after a failed editor"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
