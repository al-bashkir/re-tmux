#!/bin/sh

# Many palette queries (OSC 4 with ?) of one pane go to the terminal of the
# client and wait there for a reply or for the timer. Other clients still get
# their answers at once: the time does not grow with the square of the number.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="$TEST_TMUX -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

DIR=$(mktemp -d)
trap '$TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; rm -f $DIR/*; rmdir $DIR' 0 1 15

# 60 strings of 1000 queries each, then a title that says that all are read.
awk 'BEGIN {
	for (i = 0; i < 60; i++) {
		printf "\033]4"
		for (j = 0; j < 1000; j++) printf ";0;?"
		printf "\007"
	}
	printf "\033]2;done\007"
}' >$DIR/queries

$TMUX -f/dev/null new -d -x80 -y24 "cat" || exit 1
# The terminal is a pane of the second server. It answers a query only if it
# has a colour for the entry.
$TMUX2 -f/dev/null new -d -x80 -y24 "$TMUX attach" || exit 1
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -lt 50 ] || { echo "no client"; exit 1; }
	sleep 0.1
done

for answers in no yes; do
	[ $answers = yes ] && { $TMUX2 set -g 'pane-colours[0]' '#102030' || exit 1; }
	$TMUX respawn-pane -k -t%0 "stty raw -echo; cat $DIR/queries; cat >/dev/null" || exit 1
	slow=0
	quiet=0
	n=0
	# Until the pane has read all and the requests have expired: 1 s with no
	# slow answer.
	while [ $quiet -lt 10 ]; do
		n=$((n + 1))
		[ $n -lt 400 ] || { echo "answers $answers: the queries do not end"; exit 1; }
		start=$(date +%s%N)
		title=$(timeout 8 $TMUX display-message -p -t%0 '#{pane_title}') ||
			{ echo "answers $answers: no answer to another client in 8 s"; exit 1; }
		took=$((($(date +%s%N) - start) / 1000000))
		[ $took -gt $slow ] && slow=$took
		if [ "$title" = done ] && [ $took -lt 300 ]; then quiet=$((quiet + 1)); else quiet=0; fi
		sleep 0.1
	done
	[ -n "$VERBOSE" ] && echo "answers $answers: slowest $slow ms"
	$TMUX select-pane -t%0 -T again
done
exit 0
