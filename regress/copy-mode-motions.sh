#!/bin/sh

# copy-mode motions that no other script runs: next-paragraph,
# previous-paragraph, middle-line, next-matching-bracket,
# previous-matching-bracket, set-mark and jump-to-mark, jump-reverse after
# jump-forward, jump-backward, jump-to-forward and jump-to-backward,
# toggle-position (the position indicator of the first row), and the
# *-down-and-cancel commands, which leave the mode only at the bottom.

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

# mk NAME SHELL-COMMAND: a session of 40x10 whose pane shows the output of the
# command and then "ready"; wait (at most 10 s) for it. The key tables are vi.
mk()
{
	$TMUX new-session -d -s "$1" -x 40 -y 10 "$2; printf ready; cat" ||
		fail "new-session $1 failed"
	n=0
	while ! $TMUX capture-pane -p -t "$1" | grep -q 'ready'; do
		n=$((n + 1))
		[ $n -lt 100 ] || fail "no output of $1"
		sleep 0.1
	done
	$TMUX set -wt "$1" mode-keys vi || fail "set mode-keys failed"
}

# X SESSION COMMAND...: send-keys -X to the pane; it must print nothing.
X()
{
	t=$1
	shift
	out=$($TMUX send-keys -t "$t" -X "$@" 2>&1) || fail "send-keys -X $*: failed: $out"
	[ -z "$out" ] || fail "send-keys -X $*: printed '$out'"
}

# pos SESSION: cursor column, cursor row, scroll position and "in mode".
pos() { $TMUX display-message -p -t "$1" '#{copy_cursor_x},#{copy_cursor_y},#{scroll_position},#{pane_in_mode}'; }

# goto SESSION X Y: the cursor to the column X of the row Y of the first
# screen (the pane has no history).
goto()
{
	X "$1" history-top
	X "$1" start-of-line
	i=0
	while [ $i -lt "$3" ]; do
		X "$1" cursor-down
		i=$((i + 1))
	done
	i=0
	while [ $i -lt "$2" ]; do
		X "$1" cursor-right
		i=$((i + 1))
	done
	want "goto $2,$3 on $1" "$(pos "$1")" "$2,$3,0,1"
}

# Paragraphs: the empty lines are the borders. The cursor starts at the end of
# the text, on the last row.
mk p "printf 'first (a [b] {c}) end\n\npara two a\npara two b\n\n\npara three\nf(x[1]) = <y>\nlast line\n'"
$TMUX copy-mode -t p || fail "copy-mode failed"
want "start" "$(pos p)" "5,9,0,1"
X p history-top
want "top" "$(pos p)" "0,0,0,1"
X p next-paragraph
want "next-paragraph" "$(pos p)" "0,1,0,1"
X p next-paragraph
want "next-paragraph 2" "$(pos p)" "0,4,0,1"
X p next-paragraph
want "next-paragraph 3" "$(pos p)" "5,9,0,1"
X p next-paragraph
want "next-paragraph at the end" "$(pos p)" "5,9,0,1"
X p previous-paragraph
want "previous-paragraph" "$(pos p)" "0,5,0,1"
X p previous-paragraph
want "previous-paragraph 2" "$(pos p)" "0,1,0,1"
X p previous-paragraph
want "previous-paragraph 3" "$(pos p)" "0,0,0,1"
X p previous-paragraph
want "previous-paragraph at the top" "$(pos p)" "0,0,0,1"
X p middle-line
want "middle-line" "$(pos p)" "0,4,0,1"
X p cursor-down
X p cursor-down
X p middle-line
want "middle-line again" "$(pos p)" "0,4,0,1"

# Brackets: the match of a bracket on the same line, on another line, of a
# nested pair, from the closing bracket, and with no match. When the cursor is
# not on a bracket, the next one on the line is used.
mk b "printf 'int f(a, [b]) {\n  if (x[1]) {\n    y = (z);\n  }\n}\nunmatched ( here\nclose ) only\n\n'"
$TMUX copy-mode -t b || fail "copy-mode failed"
# bracket X Y NEXT-X,NEXT-Y PREVIOUS-X,PREVIOUS-Y
bracket()
{
	goto b "$1" "$2"
	X b next-matching-bracket
	want "next-matching-bracket at $1,$2" "$(pos b)" "$3,0,1"
	goto b "$1" "$2"
	X b previous-matching-bracket
	want "previous-matching-bracket at $1,$2" "$(pos b)" "$4,0,1"
}
bracket 5 0 12,0 5,0
bracket 7 0 11,0 7,0
bracket 10 0 9,0 10,0
bracket 0 0 12,0 0,0
bracket 3 1 10,1 3,1
bracket 6 1 9,1 6,1
bracket 9 1 7,1 7,1
bracket 10 1 5,1 5,1
bracket 11 2 11,2 11,2
bracket 2 3 12,1 12,1
bracket 0 4 14,0 14,0
bracket 10 5 6,6 10,5
bracket 6 6 10,5 10,5
bracket 0 7 0,7 0,7

# Marks: set-mark stores the cursor; jump-to-mark goes there and stores the
# place it left, so the next one goes back. Before any mark is set, the mark
# is the place where the mode started.
mk j "printf 'a1b2c3a4b5c6a7b8c9\nsecond a line\n\nlast\n'"
$TMUX2 new-session -d -x 40 -y 10 "env TERM=xterm-256color $TMUX attach -t j; sleep 100" ||
	fail "outer new-session failed"
$TMUX set -t j status off || fail "set status failed"
$TMUX copy-mode -t j || fail "copy-mode failed"
want "start" "$(pos j)" "5,4,0,1"
X j history-top
X j start-of-line
X j jump-to-mark
want "jump-to-mark before set-mark" "$(pos j)" "5,4,0,1"
X j set-mark
X j cursor-down
X j cursor-right
X j cursor-right
want "moved" "$(pos j)" "0,7,0,1"
X j jump-to-mark
want "jump-to-mark" "$(pos j)" "5,4,0,1"
X j jump-to-mark
want "jump-to-mark back" "$(pos j)" "0,7,0,1"
X j jump-to-mark
want "jump-to-mark again" "$(pos j)" "5,4,0,1"

# jump-reverse goes the other way of the last jump command: forward after
# jump-forward and jump-to-forward, backward after jump-backward and
# jump-to-backward.
X j history-top
X j start-of-line
X j jump-forward a
want "jump-forward" "$(pos j)" "6,0,0,1"
X j jump-forward a
want "jump-forward 2" "$(pos j)" "12,0,0,1"
X j jump-reverse
want "jump-reverse" "$(pos j)" "6,0,0,1"
X j jump-reverse
want "jump-reverse 2" "$(pos j)" "0,0,0,1"
X j jump-again
want "jump-again" "$(pos j)" "6,0,0,1"
X j jump-backward c
want "jump-backward" "$(pos j)" "4,0,0,1"
X j jump-reverse
want "jump-reverse after jump-backward" "$(pos j)" "10,0,0,1"
X j jump-reverse
want "jump-reverse after jump-backward 2" "$(pos j)" "16,0,0,1"
X j jump-to-forward b
want "jump-to-forward" "$(pos j)" "16,0,0,1"
X j jump-reverse
want "jump-reverse after jump-to-forward" "$(pos j)" "15,0,0,1"
X j jump-to-backward 2
want "jump-to-backward" "$(pos j)" "4,0,0,1"
X j jump-reverse
want "jump-reverse after jump-to-backward" "$(pos j)" "4,0,0,1"

# toggle-position hides the position indicator of the first row, and shows it
# again. The first row of the outer client is drawn after the command: wait
# (at most 5 s) for it.
row() { $TMUX2 capture-pane -p -t 0 | head -1; }
# rowis WHAT WANT
rowis()
{
	n=0
	while [ "$(row)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the first row is '$(row)', want '$2'"
		sleep 0.1
	done
}
X j history-top
rowis "indicator" "a1b2c3a4b5c6a7b8c9                 [0/0]"
X j toggle-position
rowis "toggle-position" "a1b2c3a4b5c6a7b8c9"
X j toggle-position
rowis "toggle-position again" "a1b2c3a4b5c6a7b8c9                 [0/0]"
$TMUX copy-mode -q -t j || fail "copy-mode -q failed"
$TMUX copy-mode -H -t j || fail "copy-mode -H failed"
X j history-top
rowis "copy-mode -H" "a1b2c3a4b5c6a7b8c9"
X j toggle-position
rowis "toggle-position after -H" "a1b2c3a4b5c6a7b8c9                 [0/0]"

# The *-down-and-cancel commands move like the commands without it, and leave
# the mode only when the pane is at the bottom: steps counts the commands
# until the mode has gone.
mk h "i=1; while [ \$i -le 40 ]; do echo line\$i; i=\$((i + 1)); done"
# steps COMMAND: how many times the command runs from the top of the history
# until the mode is left (at most 100); the position before the last one.
steps()
{
	$TMUX copy-mode -t h || fail "copy-mode failed"
	X h history-top
	X h start-of-line
	i=0
	while [ "$($TMUX display-message -p -t h '#{pane_in_mode}')" = 1 ]; do
		i=$((i + 1))
		[ $i -le 100 ] || fail "$1: the mode was not left"
		last=$(pos h)
		X h "$1"
	done
	echo "$i $last"
}
want "cursor-down-and-cancel" "$(steps cursor-down-and-cancel)" "40 0,9,1,1"
want "scroll-down-and-cancel" "$(steps scroll-down-and-cancel)" "31 0,0,1,1"
want "halfpage-down-and-cancel" "$(steps halfpage-down-and-cancel)" "7 0,0,1,1"
want "page-down-and-cancel" "$(steps page-down-and-cancel)" "4 0,0,7,1"

# page-down does not leave the mode: it stops at the last row.
$TMUX copy-mode -t h || fail "copy-mode failed"
X h history-top
X h start-of-line
for want_pos in 0,0,23 0,0,15 0,0,7 0,8,0 0,9,0 0,9,0; do
	X h page-down
	want "page-down" "$(pos h)" "$want_pos,1"
done

exit 0
