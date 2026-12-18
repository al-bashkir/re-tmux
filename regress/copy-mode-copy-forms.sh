#!/bin/sh

# copy-mode commands that copy, append or pipe text: copy-end-of-line,
# copy-line, append-selection, copy-pipe-line, copy-pipe-end-of-line, pipe,
# pipe-no-clear and the -and-cancel forms of them (they leave the mode, and
# the others keep it). A count copies more lines, a prefix names the
# automatic buffer, the pipe command is a format, and rectangle-on,
# rectangle-off and rectangle-toggle set the shape of the selection.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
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

$TMUX new-session -d -s s -x 40 -y 10 \
	"printf 'alpha beta gamma\nsecond line here\nthird\n'; printf ready; cat" ||
	fail "new-session failed"
n=0
while ! $TMUX capture-pane -p -t s | grep -q 'ready'; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no output"
	sleep 0.1
done
$TMUX set -wt s mode-keys vi || fail "set mode-keys failed"

# start COLUMN: no buffers, copy mode at the column COLUMN of the first row.
start()
{
	for b in $($TMUX list-buffers -F '#{buffer_name}'); do
		$TMUX delete-buffer -b "$b" || fail "delete-buffer $b failed"
	done
	rm -f "$OUT/f"
	$TMUX copy-mode -q -t s || fail "copy-mode -q failed"
	$TMUX copy-mode -t s || fail "copy-mode failed"
	X history-top
	X start-of-line
	i=0
	while [ $i -lt "$1" ]; do
		X cursor-right
		i=$((i + 1))
	done
}

# select: three characters from the cursor.
select3()
{
	X begin-selection
	X cursor-right
	X cursor-right
	X cursor-right
}

# state: the cursor, the mode, the selection, the number of buffers, the sample
# of the first buffer of the list and the file of the pipe, or a minus when
# there is none (a newline of the file is shown as |), after waiting (at most
# 3 s) for the file when $1 is "file".
state()
{
	if [ "$1" = file ]; then
		n=0
		while [ ! -s "$OUT/f" ] && [ $n -lt 30 ]; do
			n=$((n + 1))
			sleep 0.1
		done
	fi
	f=-
	[ -f "$OUT/f" ] && f=$(tr '\n' '|' <"$OUT/f")
	printf '%s %s [%s] [%s]\n' \
		"$($TMUX display-message -p -t s '#{copy_cursor_x},#{copy_cursor_y},#{pane_in_mode},#{selection_present}')" \
		"$($TMUX list-buffers | wc -l)" \
		"$($TMUX list-buffers -F '#{buffer_sample}' | head -n 1)" "$f"
}

# Copy the end of the line: the cursor stays and so does the mode; a count
# adds lines; -and-cancel leaves the mode.
start 6
X copy-end-of-line
want "copy-end-of-line" "$(state)" "6,0,1,0 1 [beta gamma] [-]"
start 6
X -N 2 copy-end-of-line
want "copy-end-of-line -N 2" "$(state)" "6,0,1,0 1 [beta gamma\nsecond line here] [-]"
start 6
X copy-end-of-line-and-cancel
want "copy-end-of-line-and-cancel" "$(state)" ",,0, 1 [beta gamma] [-]"

# The line: from its start, whatever the cursor column.
start 6
X copy-line
want "copy-line" "$(state)" "6,0,1,0 1 [alpha beta gamma] [-]"
start 6
X -N 2 copy-line
want "copy-line -N 2" "$(state)" "6,0,1,0 1 [alpha beta gamma\nsecond line here] [-]"
start 6
X copy-line-and-cancel
want "copy-line-and-cancel" "$(state)" ",,0, 1 [alpha beta gamma] [-]"

# The prefix names the buffer: PFX and a number.
start 6
X copy-end-of-line PFX
case $($TMUX list-buffers -F '#{buffer_name}') in
PFX[0-9]*) ;;
*) fail "prefix: the buffer is '$($TMUX list-buffers -F '#{buffer_name}')'" ;;
esac
start 6
X copy-line-and-cancel PFX
case $($TMUX list-buffers -F '#{buffer_name}') in
PFX[0-9]*) ;;
*) fail "prefix with cancel: the buffer is '$($TMUX list-buffers -F '#{buffer_name}')'" ;;
esac

# append-selection puts the text after the top buffer when that one is an
# automatic buffer, and makes a new buffer when it is not or when there is no
# buffer (the buffer that got the text is not an automatic one any more, so
# the third call makes a new one); it clears the selection; with no selection
# nothing happens; -and-cancel leaves the mode.
start 2
$TMUX set-buffer -b one "OLD:" || fail "set-buffer failed"
select3
X append-selection
want "append-selection after a named buffer" "$(state)" "5,0,1,0 2 [pha ] [-]"
select3
X append-selection
want "append-selection" "$(state)" "8,0,1,0 2 [pha  bet] [-]"
X append-selection
want "append-selection with no selection" "$(state)" "8,0,1,0 2 [pha  bet] [-]"
select3
X append-selection-and-cancel
want "append-selection-and-cancel" "$(state)" ",,0, 3 [ta g] [-]"
start 2
select3
X append-selection
want "append-selection with no buffer" "$(state)" "5,0,1,0 1 [pha ] [-]"

# The pipe commands: the file gets the text. pipe and pipe-no-clear make no
# buffer; copy-pipe and the others make one. -no-clear keeps the selection.
pipe()
{
	cmd=$1
	shift
	start 2
	select3
	X "$cmd" "cat >$OUT/f" "$@"
}
pipe pipe
want "pipe" "$(state file)" "5,0,1,0 0 [] [pha ]"
pipe pipe-no-clear
want "pipe-no-clear" "$(state file)" "5,0,1,1 0 [] [pha ]"
pipe pipe-and-cancel
want "pipe-and-cancel" "$(state file)" ",,0, 0 [] [pha ]"
pipe copy-pipe
want "copy-pipe" "$(state file)" "5,0,1,0 1 [pha ] [pha ]"
pipe copy-pipe-no-clear
want "copy-pipe-no-clear" "$(state file)" "5,0,1,1 1 [pha ] [pha ]"
pipe copy-pipe-and-cancel
want "copy-pipe-and-cancel" "$(state file)" ",,0, 1 [pha ] [pha ]"
pipe copy-pipe PFX
want "copy-pipe with a prefix" "$(state file)" "5,0,1,0 1 [pha ] [pha ]"
case $($TMUX list-buffers -F '#{buffer_name}') in
PFX[0-9]*) ;;
*) fail "copy-pipe prefix: the buffer is '$($TMUX list-buffers -F '#{buffer_name}')'" ;;
esac

# The line forms: the cursor stays; the command is run with the whole line or
# the end of it; a count adds lines.
for form in copy-pipe-line copy-pipe-end-of-line; do
	for cancel in "" -and-cancel; do
		case $form$cancel in
		copy-pipe-line)
			one="3,0,1,0 1 [alpha beta gamma] [alpha beta gamma]"
			two="3,0,1,0 1 [alpha beta gamma\nsecond line here] [alpha beta gamma|second line here]" ;;
		copy-pipe-line-and-cancel)
			one=",,0, 1 [alpha beta gamma] [alpha beta gamma]"
			two=",,0, 1 [alpha beta gamma\nsecond line here] [alpha beta gamma|second line here]" ;;
		copy-pipe-end-of-line)
			one="3,0,1,0 1 [ha beta gamma] [ha beta gamma]"
			two="3,0,1,0 1 [ha beta gamma\nsecond line here] [ha beta gamma|second line here]" ;;
		*)
			one=",,0, 1 [ha beta gamma] [ha beta gamma]"
			two=",,0, 1 [ha beta gamma\nsecond line here] [ha beta gamma|second line here]" ;;
		esac
		start 3
		X "$form$cancel" "cat >$OUT/f"
		want "$form$cancel" "$(state file)" "$one"
		start 3
		X -N 2 "$form$cancel" "cat >$OUT/f"
		want "$form$cancel -N 2" "$(state file)" "$two"
	done
done

# The command of a pipe is a format.
start 2
select3
X pipe "echo '#{pane_index}-#{session_name}' >$OUT/f"
want "pipe format" "$(state file)" "5,0,1,0 0 [] [0-s|]"

# rectangle-on, rectangle-off and rectangle-toggle set rectangle_toggle (it is
# 0 or 1 whatever the number of commands); the shape is used by the copy.
rect() { $TMUX display-message -p -t s '#{rectangle_toggle}'; }
start 2
X rectangle-on
want "rectangle-on" "$(rect)" "1"
X rectangle-off
want "rectangle-off" "$(rect)" "0"
X rectangle-off
want "rectangle-off again" "$(rect)" "0"
X rectangle-toggle
want "rectangle-toggle" "$(rect)" "1"
X rectangle-toggle
want "rectangle-toggle again" "$(rect)" "0"
# A rectangle of 3 columns and 2 rows; then the same with rectangle-off before
# the copy: the lines are whole.
start 2
X rectangle-on
X begin-selection
X cursor-down
X cursor-right
X cursor-right
X copy-selection
want "rectangle copy" "$($TMUX show-buffer | tr '\n' '|')" "pha|con"
start 2
X rectangle-on
X begin-selection
X cursor-down
X cursor-right
X cursor-right
X rectangle-off
X copy-selection
want "rectangle-off copy" "$($TMUX show-buffer | tr '\n' '|')" "pha beta gamma|secon"

exit 0
