#!/bin/sh

# A server log line (-v) is "TIME MESSAGE", as in tmux 3.8, so scripts can
# read fixed fields of it: the free of a client is
# "TIME free client ADDRESS (0 references)". tmux-rs may add the source
# location at the end of the line only.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d)
trap "rm -f $DIR/tmux-*.log; rmdir $DIR" 0 1 15
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

(cd $DIR && $TMUX -vv new -d 'sleep 100') || exit 1
$TMUX ls >/dev/null || exit 1
sleep 0.5
$TMUX kill-server 2>/dev/null
sleep 0.5

awk '
	$2 == "free" && $3 == "client" && $4 ~ /^0x/ && $5 == "(0" &&
	    $6 == "references)" { ok = 1 }
	END { exit !ok }
' $DIR/tmux-server-*.log || {
	echo "no 'TIME free client ADDRESS (0 references)' line:"
	grep 'free client' $DIR/tmux-server-*.log | head -2
	exit 1
}
exit 0
