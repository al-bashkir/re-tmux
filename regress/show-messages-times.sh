#!/bin/sh

. ./regress-common.inc

# show-messages prints the time of each message. The format tree of the command
# gets the time of each message under one key: a key that is added again takes
# the new time, so an old message has its own time and not the time of the
# newest one.
# The time has a resolution of a minute, so the script waits until the minute
# changes (at most 61 s) between two commands.

PATH=/bin:/usr/bin
TERM=screen
TZ=UTC
export TZ

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"

TMP=$(mktemp)
stop() { stop_server $TMUX; }
trap "rm -f $TMP; stop" 0 1 15
stop

fail() { echo "$1"; exit 1; }

$TMUX new -d -x80 -y24 -n first 'sleep 100' || exit 1

# Wait until the minute of now is not the minute of the first message.
minute=$(date +%H:%M)
n=0
while [ "$(date +%H:%M)" = "$minute" ]; do
	n=$((n + 1))
	[ $n -gt 650 ] && fail "the minute did not change"
	sleep 0.1
done
$TMUX new-window -d -n second 'sleep 100' || exit 1

# The newest message is the first line: its time is later than the time of the
# oldest message, which is the last line.
$TMUX show-messages >$TMP || exit 1
newest=$(sed -n '1p' $TMP | cut -d: -f1,2)
oldest=$(sed -n '$p' $TMP | cut -d: -f1,2)
case "$newest$oldest" in
[0-9][0-9]:[0-9][0-9][0-9][0-9]:[0-9][0-9]) ;;
*) fail "no times: $(cat $TMP)" ;;
esac
[ "$newest" != "$oldest" ] || fail "the newest and the oldest message have the time $newest"

exit 0
