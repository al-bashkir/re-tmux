#!/bin/sh

# window_linked and window_linked_sessions count the sessions that hold a
# window, not its references; a session group counts once for the sessions in
# it. A window in a session group is linked (it is in more than one session).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

F='#{window_linked} #{window_linked_sessions}'
$TMUX new -d -s a cat || exit 1
$TMUX new -d -s g -t a || exit 1
$TMUX new -d -s o cat || exit 1
$TMUX link-window -s a:0 -t o:5 || exit 1

# In the group (a and g) and in o.
[ "$($TMUX display -p -t a:0 "$F")" = "1 2" ] || exit 1
# Only in o.
[ "$($TMUX display -p -t o:0 "$F")" = "0 1" ] || exit 1
# A window made in one session of a group is also in the other.
$TMUX new-window -d -t g || exit 1
[ "$($TMUX display -p -t a:1 "$F")" = "1 1" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
