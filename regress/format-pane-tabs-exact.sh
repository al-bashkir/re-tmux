#!/bin/sh

# #{pane_tabs} is the list of tab stops and nothing more: the text of the
# buffer ends at its length (it has no NUL), so no bytes after it show.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y5 -s a || exit 1
$TMUX new -d -x80 -y5 -s b -t a || exit 1
i=0
while [ $i -lt 10 ]; do
	v=$($TMUX display -p -t a '#{pane_tabs}')
	[ "$v" = "8,16,24,32,40,48,56,64,72" ] || { echo "pane_tabs: [$v]"; $TMUX kill-server; exit 1; }
	v=$($TMUX display -p -t a '#{session_group_list}')
	[ "$v" = "a,b" ] || { echo "session_group_list: [$v]"; $TMUX kill-server; exit 1; }
	i=$((i + 1))
done
$TMUX kill-server 2>/dev/null
exit 0
