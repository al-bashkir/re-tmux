#!/bin/sh

# The i key in tree mode shows the information about the session, window and
# pane of the current item instead of the preview (tmux c0f213b056). The title
# of the box says which view it is. The Sessions line lists every session that
# links the window (5be44a6c03), not only those where it is the current window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# count text: how many lines of the outer screen hold the text.
count() { $TMUX2 capture-pane -p -t a | grep -c "$1"; }

$TMUX new -d -x100 -y80 -s main 'printf AAAA; cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -n tgt 'printf BBBB; cat' || exit 1
$TMUX new -d -x100 -y80 -s other 'cat' || exit 1
# main:tgt is linked into "other" but is the current window of neither.
$TMUX link-window -d -s main:tgt -t other:5 || exit 1
$TMUX2 new -d -x100 -y80 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" || exit 1
sleep 1

# The default view is the preview.
$TMUX choose-tree -w -f '#{==:#{window_name},tgt}' -t main:0 || exit 1
sleep 1
[ "$(count 'view: preview')" = 1 ] || fail "default: not the preview view"
[ "$(count 'Activity Time')" = 0 ] || fail "default: info shown"

# The i key shows the information and then the preview again. The tree has
# the session main, its window tgt, the session other and its window tgt: j
# selects the first window.
$TMUX send-keys -t main:0 j i
sleep 1
[ "$(count 'view: info')" = 1 ] || fail "i: not the info view"
for text in 'Window  ' 'Size  ' 'Panes  ' 'Sessions  ' 'Flags  ' 'Session  ' \
    'Created Time' 'Attached Time' 'Clients  ' 'Windows  ' 'Group  '; do
	[ "$(count "$text")" -ge 1 ] || fail "i: no '$text'"
done
[ "$(count 'Sessions .*main other')" = 1 ] || fail "i: Sessions is not 'main other'"
[ "$(count 'Command  ')" = 0 ] || fail "i: a pane line for a window item"
$TMUX send-keys -t main:0 i
sleep 1
[ "$(count 'view: preview')" = 1 ] || fail "i again: not the preview view"
$TMUX send-keys -t main:0 q
sleep 0.5

# A pane item has the pane lines too, and no Started At line.
$TMUX choose-tree -t main:0 -f '#{==:#{window_name},tgt}' || exit 1
sleep 1
$TMUX send-keys -t main:0 g j j i
sleep 1
for text in 'Pane  ' 'Title  ' 'Command  ' 'Path  ' 'TTY  ' 'Position  ' 'Mode  '; do
	[ "$(count "$text")" -ge 1 ] || fail "pane: no '$text'"
done
[ "$(count 'Started At')" = 0 ] || fail "pane: Started At is shown"
$TMUX send-keys -t main:0 q
sleep 0.5

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
