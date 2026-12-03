#!/bin/sh

# source-file in a hook that runs without a client changes the depth counter
# of the same client when it is done (tmux b170c19274 "Change correct depth
# counter for source-file when used from hooks"). A control client stays
# attached; the hook runs many times, and a source-file of the control client
# must not hit the limit of nested files.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

dir=$(mktemp -d) || exit 1
trap 'rm -rf "$dir"; $TMUX kill-server 2>/dev/null' 0 1 15
echo "set -g @x done" >"$dir/a.conf"

$TMUX new -d -s s 'sleep 100' || exit 1
$TMUX set -g @x none || exit 1
$TMUX set-hook -g pane-exited "source-file $dir/a.conf" || exit 1

i=0
while [ $i -lt 60 ]; do
	echo "new-window -d 'true'"
	i=$((i + 1))
done >"$dir/cmds"
echo "source-file $dir/a.conf" >>"$dir/cmds"

( cat "$dir/cmds"; sleep 3 ) | $TMUX -C attach -t s >"$dir/out" 2>&1
if grep -q "too many nested files" "$dir/out"; then
	echo "too many nested files:"
	grep -B2 -A2 "too many nested files" "$dir/out" | head
	exit 1
fi
[ "$($TMUX show -gv @x)" = done ] || { echo "the hook did not run"; exit 1; }

exit 0
