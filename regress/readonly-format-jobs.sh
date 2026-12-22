#!/bin/sh

# The formats that a read-only client gives to its commands start no #() jobs.
# The hooks of the owner still start them, also for a command of that client.
# Fails on tmux 3.8 on purpose: C 3.8 runs the jobs of a read-only client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d)
trap '$TMUX kill-server 2>/dev/null; rm -f $DIR/*; rmdir $DIR' 0 1 15

$TMUX -f/dev/null new -d -s s || exit 1
$TMUX set-hook -g after-list-clients "display-message -p '#(touch $DIR/hook)'" || exit 1
cat >$DIR/in <<EOF
list-clients -F '#(touch $DIR/format)'
list-clients -f '#(touch $DIR/filter)'
copy-mode
send-keys -X -N '#(touch $DIR/count)' cursor-up
attach-session -r -t s -c '#(touch $DIR/cwd)'
list-clients -F end
EOF
$TMUX -C attach -r -t s <$DIR/in >$DIR/out 2>&1
grep -q '^end$' $DIR/out || { echo "no output at the end:"; cat $DIR/out; exit 1; }

# A client that is not read-only still starts them. A job stops when its client
# exits, maybe before it did anything, so the commands are repeated.
rc=0
n=0
until [ -e $DIR/owner ] && [ -e $DIR/hook ]; do
	$TMUX list-clients -F x >/dev/null
	$TMUX display-message -p "#(touch $DIR/owner)" >/dev/null
	n=$((n + 1))
	[ $n -lt 50 ] || { echo "no job of the owner:"; ls $DIR; rc=1; break; }
	sleep 0.1
done
sleep 0.5

for i in format filter count cwd; do
	[ -e $DIR/$i ] && { echo "a read-only client started the job: $i"; rc=1; }
done
exit $rc
