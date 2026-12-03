#!/bin/sh

# Copy mode can update itself as the pane changes (tmux 8cb4aabb8b, GitHub
# issue 5165): refresh-on and refresh-off, refresh-toggle, and refresh-now for
# the key r.
# This replaces refresh-from-pane. The view stays on the same lines when it is
# scrolled back, and follows the output when it is at the bottom.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

FIFO=$(mktemp -u)
mkfifo $FIFO || exit 1
trap "rm -f $FIFO" 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX -f/dev/null new -d -x20 -y10 "seq 1 30; while read l; do echo \$l; done <$FIFO" || exit 1
exec 3>$FIFO
sleep 1

# shows TEXT: is TEXT in the screen of the mode?
shows() { $TMUX capture-pane -M -p | grep -q "^$1\$"; }

$TMUX copy-mode || exit 1

# Without the refresh the mode does not see the new output.
echo new1 >&3
sleep 0.5
shows new1 && fail "new1 shown without refresh"

# refresh-on: new output (and what was missed) is shown.
$TMUX send-keys -X refresh-on || fail "refresh-on"
echo new2 >&3
sleep 0.5
shows new1 || fail "new1 not shown after refresh-on"
shows new2 || fail "new2 not shown with refresh on"

# refresh-off stops it.
$TMUX send-keys -X refresh-off || fail "refresh-off"
echo new3 >&3
sleep 0.5
shows new3 && fail "new3 shown with refresh off"

# refresh-toggle turns it on and off.
$TMUX send-keys -X refresh-toggle || fail "refresh-toggle"
echo new4 >&3
sleep 0.5
shows new4 || fail "new4 not shown after toggle on"
$TMUX send-keys -X refresh-toggle || fail "refresh-toggle off"
echo new5 >&3
sleep 0.5
shows new5 && fail "new5 shown after toggle off"

$TMUX send-keys -X cancel

# refresh-now updates the mode once and leaves the refresh off; the key r is
# bound to it (tmux 4a9dbac435 "Add a refresh-now command and change the r
# binding back to it in copy mode").
$TMUX copy-mode || exit 1
echo once1 >&3
sleep 0.5
shows once1 && fail "once1 shown without refresh"
$TMUX send-keys -X refresh-now || fail "refresh-now"
shows once1 || fail "once1 not shown after refresh-now"
echo once2 >&3
sleep 0.5
shows once2 && fail "once2 shown: refresh-now turned the refresh on"
$TMUX send-keys r
sleep 0.5
shows once2 || fail "once2 not shown after the r key"
[ "$($TMUX display -p '#{refresh_active}')" = 0 ] || fail "the r key turned the refresh on"
$TMUX send-keys -X cancel

# Scrolled back: the view stays on the same lines while the history grows.
$TMUX copy-mode || exit 1
$TMUX send-keys -X -N 5 scroll-up || exit 1
top() { $TMUX display -p '#{e|-:#{history_size},#{scroll_position}}'; }
before=$(top)
$TMUX send-keys -X refresh-on || fail "refresh-on 2"
for i in 1 2 3 4 5 6 7 8 9 10; do echo more$i >&3; done
sleep 1
after=$(top)
[ "$before" = "$after" ] || fail "scrolled back: before=$before after=$after"

$TMUX kill-server 2>/dev/null
exit 0
