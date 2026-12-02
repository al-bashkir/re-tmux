#!/bin/sh

# The format of a subscription is expanded without jobs (tmux 699b18414d "Do
# not allow jobs in monitor formats", 79b83600af): a #( ... ) in the format of
# a control mode subscription (refresh-client -B) or of a hook subscription
# (set-hook -B) is empty and never runs a shell. The subscriptions work: the
# value without the job is reported, and the hook runs when it changes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
trap "rm -rf $DIR; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX new -d -x80 -y24 -s Y 'sleep 100' || exit 1

# Control mode: the shell command in the format does not run, the rest of the
# format is the value.
(
	sleep 1
	printf "refresh-client -B 'sub1::#(touch $DIR/job1)abc'\n"
	printf "refresh-client -B 'sub2:%%*:#(touch $DIR/job2)#{pane_id}'\n"
	printf "refresh-client -B 'sub3:@*:#(touch $DIR/job3)#{window_name}'\n"
	sleep 3
) | $TMUX -C attach -t Y >"$DIR/control" 2>&1
grep -q '^%subscription-changed sub1 \$0 - - - : abc$' "$DIR/control" || fail "sub1: $(cat "$DIR/control")"
grep -q '^%subscription-changed sub2 \$0 @0 0 %0 : %0$' "$DIR/control" || fail "sub2: $(cat "$DIR/control")"
[ ! -e "$DIR/job1" ] || fail "control mode subscription of a session ran a shell"
[ ! -e "$DIR/job2" ] || fail "control mode subscription of all panes ran a shell"
[ ! -e "$DIR/job3" ] || fail "control mode subscription of all windows ran a shell"

# Hooks: the format changes with the name of the window, so the hook runs once.
# A shell command in the format does not run and does not stop the hook.
$TMUX set-hook -B "@hs::#(touch $DIR/job4)#{session_name}" "run-shell \"touch $DIR/ran4\"" || fail "set-hook -B session"
$TMUX set-hook -B "@hp:%*:#(touch $DIR/job5)#{pane_title}" "run-shell \"touch $DIR/ran5\"" || fail "set-hook -B panes"
$TMUX set-hook -B "@hw:@*:#(touch $DIR/job6)#{window_name}" "run-shell \"touch $DIR/ran6\"" || fail "set-hook -B windows"
sleep 2
$TMUX rename-session other || fail "rename-session"
$TMUX select-pane -T changed || fail "select-pane -T"
$TMUX rename-window other || fail "rename-window"
sleep 3
for n in 4 5 6; do
	[ -e "$DIR/ran$n" ] || fail "the hook $n did not run"
	[ ! -e "$DIR/job$n" ] || fail "the subscription of hook $n ran a shell"
done

exit 0
