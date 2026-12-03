#!/bin/sh

# choose-tree and choose-client take -h: the pane that holds the mode is left
# out of the tree and of the previews. choose-client shows the last pane of the
# window when the active pane is the one that holds the mode.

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

# %0 prints AAAA; %1 (active, 30 rows) prints BBBB and holds the mode.
$TMUX new -d -x100 -y40 -s main 'printf AAAA; cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX splitw -l 30 'printf BBBB; cat' || exit 1
$TMUX2 new -d -x100 -y40 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# Without -h the tree lists both panes and the window preview shows both.
$TMUX choose-tree -t %1 || exit 1
$TMUX send-keys -t %1 Home Down
sleep 1
[ "$(count '^(.*) .* [01]: cat')" = 2 ] || fail "tree: not two panes"
[ "$(count BBBB)" = 1 ] || fail "tree: BBBB is not in the preview"
$TMUX send-keys -t %1 q
sleep 0.5

# With -h the pane of the mode is neither in the tree nor in the preview.
$TMUX choose-tree -h -t %1 || exit 1
$TMUX send-keys -t %1 Home Down
sleep 1
[ "$(count '^(.*) .* [01]: cat')" = 1 ] || fail "tree -h: not one pane"
[ "$(count BBBB)" = 0 ] || fail "tree -h: BBBB is in the preview"
# AAAA is in %0 itself and in the preview.
[ "$(count AAAA)" = 2 ] || fail "tree -h: AAAA is not in the preview"
$TMUX send-keys -t %1 q
sleep 0.5

# choose-client previews the active pane, which is the one of the mode.
$TMUX choose-client -t %1 || exit 1
sleep 1
[ "$(count BBBB)" = 1 ] || fail "client: BBBB is not in the preview"
$TMUX send-keys -t %1 q
sleep 0.5

$TMUX choose-client -h -t %1 || exit 1
sleep 1
[ "$(count BBBB)" = 0 ] || fail "client -h: BBBB is in the preview"
[ "$(count AAAA)" = 2 ] || fail "client -h: the last pane is not in the preview"
$TMUX send-keys -t %1 q
sleep 0.5

# Without any other pane there is nothing to preview (and no crash).
$TMUX kill-pane -t %0 || exit 1
$TMUX choose-tree -h -t %1 || exit 1
$TMUX send-keys -t %1 Home Down
sleep 0.5
$TMUX choose-client -h -t %1 || exit 1
sleep 0.5
$TMUX has-session || fail "server died"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
