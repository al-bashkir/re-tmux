#!/bin/sh

# copy-mode: a mouse drag that reaches the first or the last row of the pane
# scrolls the text by one line (the drag timer then looks at the cursor row and
# stops, as the cursor is not at the border any more), and the selection goes
# on; the copy_cursor_hyperlink format is the hyperlink at the cursor.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# X COMMAND...: send-keys -X to the pane; it must print nothing.
X()
{
	out=$($TMUX send-keys -t s -X "$@" 2>&1) || fail "send-keys -X $*: failed: $out"
	[ -z "$out" ] || fail "send-keys -X $*: printed '$out'"
}

# The first line has a link on the four letters of LINK and then a plain text;
# 60 lines of numbers follow.
$TMUX new-session -d -s s -x 40 -y 10 \
	"printf '\\033]8;;http://example.com\\033\\\\LINK\\033]8;;\\033\\\\ plain\\n'; seq 1 60; printf ready; cat" ||
	fail "new-session failed"
n=0
while ! $TMUX capture-pane -p -t s | grep -q 'ready'; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no output"
	sleep 0.1
done
$TMUX set -g status off || fail "set status failed"
$TMUX set -g mouse on || fail "set mouse failed"
$TMUX set -wt s mode-keys vi || fail "set mode-keys failed"
# The end of a drag would copy the selection and leave the mode.
for t in copy-mode copy-mode-vi; do
	$TMUX unbind -T $t MouseDragEnd1Pane || fail "unbind failed"
done
$TMUX2 new-session -d -x 40 -y 10 "env TERM=xterm-256color $TMUX attach" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
OUTER=$($TMUX2 list-panes -F '#{pane_id}' | head -n 1)
[ -n "$OUTER" ] || fail "no outer pane"

# mouse SEQUENCE: send mouse events (SGR) to the client in the outer server.
mouse() { $TMUX2 send-keys -t "$OUTER" -l "$(printf "$1")" || fail "send-keys failed"; }

# pos: the scroll position, the cursor row and whether a selection is shown.
pos() { $TMUX display-message -p -t s '#{scroll_position},#{copy_cursor_y},#{selection_present}'; }

# waitpos WHAT WANT: wait (at most 5 s) until pos is WANT.
waitpos()
{
	n=0
	while [ "$(pos)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: got '$(pos)', want '$2'"
		sleep 0.1
	done
}

# Scrolled 20 lines down from the top of the history: 32 lines up.
mid()
{
	$TMUX copy-mode -q -t s || fail "copy-mode -q failed"
	$TMUX copy-mode -t s || fail "copy-mode failed"
	X history-top
	X -N 20 scroll-down
	want "start" "$(pos)" "32,0,0"
}

# A press at the row 5 and a drag to the first row: the text scrolls by one
# line, the cursor is on the second row, the selection is made. It stays so
# after the button is up and some time.
mid
mouse '\033[<0;3;5M\033[<32;3;1M'
waitpos "drag to the first row" "33,1,1"
mouse '\033[<0;3;1m'
sleep 0.3
want "after the release at the first row" "$(pos)" "33,1,1"

# A drag to the last row: one line down.
mid
mouse '\033[<0;3;5M\033[<32;3;10M'
waitpos "drag to the last row" "31,8,1"
mouse '\033[<0;3;10m'
sleep 0.3
want "after the release at the last row" "$(pos)" "31,8,1"

# A drag that stays inside the pane does not scroll.
mid
mouse '\033[<0;3;5M\033[<32;3;7M'
waitpos "drag inside" "32,6,1"
mouse '\033[<0;3;7m'
sleep 0.3
want "after the release inside" "$(pos)" "32,6,1"

# copy_cursor_hyperlink: the link of the cell under the cursor, empty for a
# cell with no link and in the lines below.
$TMUX copy-mode -q -t s || fail "copy-mode -q failed"
$TMUX copy-mode -t s || fail "copy-mode failed"
X history-top
link() { $TMUX display-message -p -t s '#{copy_cursor_x},#{copy_cursor_y} [#{copy_cursor_hyperlink}]'; }
want "link at the start" "$(link)" "0,0 [http://example.com]"
X cursor-right
want "link, column 1" "$(link)" "1,0 [http://example.com]"
X -N 2 cursor-right
want "link, column 3" "$(link)" "3,0 [http://example.com]"
X cursor-right
want "no link after the text" "$(link)" "4,0 []"
X -N 2 cursor-right
want "no link in the plain text" "$(link)" "6,0 []"
X cursor-down
want "no link in the next line" "$(link)" "0,1 []"

exit 0
