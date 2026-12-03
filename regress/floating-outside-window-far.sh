#!/bin/sh

# A floating pane that is completely outside the window (to the right or to the
# left, far away) does not cover or delete anything of the panes below it, and
# the redraw ends. The redraw code of tmux-rs once split the visible ranges of a
# line for ever when the left edge of the pane was beyond the right edge of the
# window, and it hid the whole line for a pane that was completely left of the
# window. The server runs with a memory limit so that a loop ends in a failure.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

(ulimit -v 4000000; $TMUX new -d -x80 -y24 "printf '\\033[2J\\033[9;1HTILEDTILEDTILED'; sleep 100") || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -d -x 30 -y 10 -X 20 -Y 6 'sleep 100' || fail "new-pane"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# shown: the tiled text is on the outer screen.
shown() { $TMUX2 capture-pane -p -t a | grep -c TILEDTILEDTILED; }
[ "$(shown)" = 1 ] || fail "start: no text"

for a in '-R 200' '-L 400' '-D 100' '-U 100' '-X 79'; do
	$TMUX move-pane -t %1 $a || fail "move-pane $a"
	sleep 1
	$TMUX display -p ok >/dev/null || fail "move-pane $a: the server does not answer"
	[ "$(shown)" = 1 ] || fail "move-pane $a: the text is gone"
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
