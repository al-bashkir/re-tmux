#!/bin/sh

. ./regress-common.inc

# A client that is smaller than its window shows the part of the window that
# has the cursor of the active pane. window_offset_x and window_offset_y give
# the offset of that part, and they are empty for a window that fits. The
# offset follows the cursor (at the left and top edges, in the middle, and at
# the right and bottom edges), stays where refresh-client -R and -D put it
# until refresh-client -c, and a window that fits has no offset.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

stop() { stop_server $TMUX2; stop_server $TMUX; }
stop

fail() { echo "$1"; stop; exit 1; }

# offset: the offsets of the client, as "X Y" ("- -" if the window fits, and the
# formats are empty).
offset() {
	o=$($TMUX display-message -c "$client" -p '[#{window_offset_x}] [#{window_offset_y}]')
	[ "$o" = "[] []" ] && o="- -" || o=$(echo "$o" | tr -d '[]')
	echo "$o"
}

# wait_offset WHAT WANT: wait until the offset is WANT (the update follows the
# cursor after a short timer).
wait_offset() {
	n=0
	while [ "$(offset)" != "$2" ]; do
		n=$((n + 1))
		[ $n -gt 50 ] && fail "$1: offset '$(offset)', not '$2'"
		sleep 0.1
	done
}

# cursor ROW COL: move the cursor of the pane (1-based, as the escape does).
cursor() { $TMUX send-keys -t :. "printf '\\033[$1;$2H'" Enter; }

$TMUX new -d -x80 -y24 "env PS1= sh" || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX set -g status off || exit 1
$TMUX resize-window -x80 -y24 || exit 1
$TMUX2 new -d -x30 -y9 "env TERM=screen $TMUX attach" || exit 1
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no client"
	sleep 0.1
done
client=$($TMUX list-clients -F '#{client_name}')

# The window (80x24) is bigger than the client (30x9).
wait_offset start "0 0"

# At the right and bottom edges the part ends at the edge of the window.
cursor 20 70
wait_offset "right and bottom" "50 15"

# In the middle the part is centred on the column and ends on the row.
cursor 12 40
wait_offset "middle" "24 3"

# At the left and top edges the part starts at the edge.
cursor 3 5
wait_offset "left and top" "0 0"

# A pan (refresh-client -R, -D) keeps the part where it is while the cursor moves.
$TMUX refresh-client -t "$client" -R 7 || fail "refresh-client -R"
$TMUX refresh-client -t "$client" -D 2 || fail "refresh-client -D"
wait_offset "pan" "7 2"
cursor 20 70
sleep 1
[ "$(offset)" = "7 2" ] || fail "pan moved with the cursor: '$(offset)'"

# The pan is over after refresh-client -c: the part follows the cursor again.
$TMUX refresh-client -t "$client" -c || fail "refresh-client -c"
cursor 20 70
wait_offset "after the pan" "50 15"

# A window that fits (resized to the client) has no offset.
$TMUX resize-window -x30 -y9 || fail "resize-window"
wait_offset "fits" "- -"

stop
exit 0
