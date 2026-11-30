#!/bin/sh

# After swap-pane between windows, each pane has the size that its own state
# gives: a pane in the alternate screen has no scrollbar, so it has one more
# column than a pane in the normal screen.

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
$TMUX new-window -d -n alt "printf '\\033[?1049h'; sleep 30" || exit 1
sleep 1
normal=$($TMUX display -p -t main '#{pane_id}')
alt=$($TMUX display -p -t alt '#{pane_id}')
[ "$(width $normal)" = 39 ] || fail "normal screen: $(width $normal)"
[ "$(width $alt)" = 40 ] || fail "alternate screen: $(width $alt)"

$TMUX swap-pane -d -s $normal -t $alt || exit 1
[ "$($TMUX display -p -t $normal '#{window_name}')" = alt ] || fail "not swapped"
[ "$(width $normal)" = 39 ] || fail "normal screen after swap: $(width $normal)"
[ "$(width $alt)" = 40 ] || fail "alternate screen after swap: $(width $alt)"

$TMUX kill-server 2>/dev/null
exit 0
