#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 goes on by characters in a word or line selection.

# copy-mode: a mouse drag that starts in the selection of a word or of a line
# goes on by words or lines, a drag that starts outside it makes a new selection, and a
# drag in a copy mode that shows line numbers keeps the place of the text (the
# numbers are not part of the text); the end of the drag copies the selection.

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

# Eight lines of text like "line 02 abc defghi"; the pane has no history.
$TMUX new-session -d -s s -x 40 -y 10 \
	"i=0; while [ \$i -lt 8 ]; do printf 'line %02d abc defghi\\n' \$i; i=\$((i + 1)); done; printf ready; cat" ||
	fail "new-session failed"
n=0
while ! $TMUX capture-pane -p -t s | grep -q 'ready'; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no output"
	sleep 0.1
done
$TMUX set -g status off || fail "set status failed"
$TMUX set -g mouse on || fail "set mouse failed"
# The default of mode-keys follows EDITOR and VISUAL.
$TMUX set -g mode-keys emacs || fail "set mode-keys failed"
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

# mouse SEQUENCE: send mouse events (SGR) to the client in the outer server. The wait is longer
# than double-click-time: a press that comes sooner after the last one is a double click.
mouse()
{
	sleep 0.5
	$TMUX2 send-keys -t "$OUTER" -l "$(printf "$1")" || fail "send-keys failed"
}

X()
{
	out=$($TMUX send-keys -t s -X "$@" 2>&1) || fail "send-keys -X $*: failed: $out"
	[ -z "$out" ] || fail "send-keys -X $*: printed '$out'"
}

# start: copy mode with the cursor at the top; then go to column $2 of row $1.
start()
{
	$TMUX copy-mode -q -t s || fail "copy-mode -q failed"
	$TMUX copy-mode -t s || fail "copy-mode failed"
	X history-top
	[ "$1" -eq 0 ] || X -N "$1" cursor-down
	X start-of-line
	[ "$2" -eq 0 ] || X -N "$2" cursor-right
}

# chk NAME WANT: the end of the drag copied WANT (the lines joined with |) and left the mode.
chk()
{
	n=0
	while [ "$($TMUX display-message -p -t s '#{pane_in_mode}')" != 0 ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: still in copy mode"
		sleep 0.1
	done
	got=$($TMUX show-buffer 2>&1 | tr '\n' '|')
	$TMUX delete-buffer 2>/dev/null
	[ "$got" = "$2" ] || fail "$1: got [$got], want [$2]"
}

# A word is selected; a drag that starts in it goes on by words.
start 2 14
X select-word
mouse '\033[<0;16;3M\033[<32;18;3M\033[<32;10;4M\033[<0;10;4m'
chk "word, in the word" "defghi|line 03 abc"

# A word is selected; a drag that starts outside it makes a selection by characters.
start 2 14
X select-word
mouse '\033[<0;4;5M\033[<32;6;5M\033[<32;8;5M\033[<0;8;5m'
chk "word, outside" "e 04"

# A line is selected; a drag that starts in it goes on by lines.
start 3 4
X select-line
mouse '\033[<0;7;4M\033[<32;7;5M\033[<32;7;6M\033[<0;7;6m'
chk "line, in the line" "line 03 abc defghi|line 04 abc defghi|line 05 abc defghi"

# With line numbers the text starts at the right of them.
$TMUX set -w -t s copy-mode-line-numbers absolute || fail "set line numbers failed"
start 1 0
mouse '\033[<0;12;4M\033[<32;14;4M\033[<32;16;5M\033[<0;16;5m'
chk "line numbers" " abc defghi|line 04 abc"

# A drag in a pane that is not in a mode enters copy mode (copy-mode -M) with the selection, and
# no line numbers.
$TMUX set -wu -t s copy-mode-line-numbers || fail "unset line numbers failed"
mouse '\033[<0;4;5M\033[<32;6;5M\033[<32;9;5M\033[<0;9;5m'
chk "copy-mode -M" "e 04 "

exit 0
