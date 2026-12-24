#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# A floating pane is moved and resized with the mouse over tiled panes with pane status lines and
# scrollbars, beside the agents sidebar, with a status line at the top. After each drag the
# terminal shows what a redraw of the whole client shows: the partial redraw leaves no old cell.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

DIR=$(mktemp -d) || exit 1

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$DIR/partial" "$DIR/full" "$DIR/before" "$DIR/fill.sh"
	rmdir "$DIR"
}
fail() {
	echo "$1" >&2
	cleanup
	exit 1
}

screen() { $TMUX2 capture-pane -p -e; }
# settle FILE: capture the screen into FILE when two captures 0.3 s apart are the same.
settle() {
	n=0
	screen >"$1"
	while :; do
		sleep 0.3
		new=$(screen)
		[ "$new" = "$(cat "$1")" ] && return
		printf '%s\n' "$new" >"$1"
		n=$((n + 1))
		[ $n -le 30 ] || fail "the screen does not settle"
	done
}
send() {
	$TMUX2 send-keys -l "$(printf "$1")" || fail "send-keys failed"
	sleep 0.1
}

# drag NAME COLUMN ROW TO_COLUMN TO_ROW: drag with button 1 (positions of the terminal, from 1),
# then compare the screen with a redraw of the whole client.
drag() {
	settle "$DIR/before"
	send "\033[<0;$2;$3M"
	send "\033[<32;$(( ($2 + $4) / 2 ));$(( ($3 + $5) / 2 ))M"
	send "\033[<32;$4;$5M"
	send "\033[<0;$4;$5m"
	settle "$DIR/partial"
	cmp -s "$DIR/before" "$DIR/partial" && fail "$1: the drag changed nothing"
	$TMUX refresh-client -t "$client" || fail "$1: refresh-client failed"
	settle "$DIR/full"
	if ! cmp -s "$DIR/partial" "$DIR/full"; then
		diff "$DIR/partial" "$DIR/full" >&2
		fail "$1: the screen is not what a full redraw shows"
	fi
}

stop_server $TMUX2
stop_server $TMUX

cat >"$DIR/fill.sh" <<'EOF'
i=0
while [ $i -lt 60 ]; do
	printf '%s line %s abcdefghij klmnopqrst\n' "$1" $i
	i=$((i+1))
done
sleep 100
EOF

$TMUX new -d -x90 -y24 "sh '$DIR/fill.sh' LEFT" || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g status-position top || exit 1
$TMUX set -g status-interval 0 || exit 1
$TMUX set -g automatic-rename off || exit 1
$TMUX set -g pane-border-status top || exit 1
$TMUX set -g pane-scrollbars on || exit 1
$TMUX split-window -h "sh '$DIR/fill.sh' RIGHT" || exit 1
$TMUX2 new -d -x90 -y24 "env TERM=xterm-256color $TEST_TMUX -u -f/dev/null -Ltest attach" || exit 1
$TMUX2 set -g status off || exit 1
wait_for_clients 1 $TMUX || fail "no client"
client=$($TMUX list-clients -F '#{client_name}')
$TMUX2 send-keys C-b a || exit 1
wait_until sh -c "[ \$($TMUX display -p -c '$client' '#{window_width}') -lt 90 ]" ||
	fail "no sidebar"
# Keys go to the panes again.
$TMUX2 send-keys q
float=$($TMUX new-pane -P -F '#{pane_id}' -x 24 -y 8 -X 8 -Y 5 "sh '$DIR/fill.sh' FLOAT") ||
	fail "new-pane failed"
settle "$DIR/before"

off=$((90 - $($TMUX display -p -c "$client" '#{window_width}')))
# place: the position of the floating pane: left, top, width, height.
place() {
	set -- $($TMUX display -p -t "$float" '#{pane_left} #{pane_top} #{pane_width} #{pane_height}')
	left=$1 top=$2 width=$3 height=$4
}
# move NAME DX DY: drag the top border; the status line is one row above the window.
move() {
	place
	col=$((off + left + width / 2 + 1))
	row=$((top + 1))
	drag "$1" $col $row $((col + $2)) $((row + $3))
}
# size NAME DX DY: drag the bottom right corner.
size() {
	place
	col=$((off + left + width + 1))
	row=$((top + height + 2))
	drag "$1" $col $row $((col + $2)) $((row + $3))
}

move "right over the border of the panes" 25 2
move "to the sidebar" -40 -1
size "larger" 20 5
size "smaller" -15 -4
move "to the scrollbar at the right" 45 6
move "back to the middle" -20 -8

cleanup
exit 0
