#!/bin/sh

# refresh-from-pane keeps the view on the same lines: the scroll offset is
# counted from the top of the history, so it grows when the pane scrolls.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

FIFO=$(mktemp -u)
mkfifo $FIFO || exit 1
trap "rm -f $FIFO" 0 1 15

$TMUX -f/dev/null new -d -x20 -y10 "seq 1 100; while read l; do echo \$l; done <$FIFO" || exit 1
exec 3>$FIFO
sleep 1

$TMUX copy-mode || exit 1
$TMUX send-keys -X -N 5 scroll-up || exit 1
top() {
	$TMUX display -p '#{e|-:#{history_size},#{scroll_position}}'
}
before=$(top)

# Ten more lines of output; the history grows by ten.
for i in 1 2 3 4 5 6 7 8 9 10; do echo line$i >&3; done
sleep 1
$TMUX send-keys -X refresh-from-pane || exit 1
after=$(top)

$TMUX kill-server 2>/dev/null
[ "$before" = "$after" ] || { echo "before=$before after=$after"; exit 1; }
exit 0
