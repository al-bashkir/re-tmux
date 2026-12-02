#!/bin/sh

# The filter of choose-tree applies to every pane of a window, also when the
# window has more than one pane: a window with no matching pane is left out
# (tmux b05f0abeeb "Do not ignore filter when >1 pane").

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

# Window "hit" has two panes and one of them is called wanted; window "miss"
# has two panes and none; window "solo" has one pane that does not match.
$TMUX new -d -x100 -y40 -s main -n hit 'cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX splitw -t main:hit 'cat' || exit 1
$TMUX select-pane -t main:hit.1 -T wanted || exit 1
$TMUX neww -d -n miss 'cat' || exit 1
$TMUX splitw -t main:miss 'cat' || exit 1
$TMUX neww -d -n solo 'cat' || exit 1
$TMUX2 new -d -x100 -y40 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" || exit 1
sleep 1

$TMUX choose-tree -f '#{==:#{pane_title},wanted}' -t main:hit.0 || exit 1
sleep 1
[ "$(count ': hit')" -ge 1 ] || fail "the window with a matching pane is missing"
[ "$(count ': miss')" = 0 ] || fail "the window with two panes and no match is listed"
[ "$(count ': solo')" = 0 ] || fail "the window with one pane and no match is listed"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
