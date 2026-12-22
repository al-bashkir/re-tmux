#!/bin/sh

# With emacs keys a selection can be empty, for example from the end of a line
# to the end of the line. It is still a selection: copy-pipe-end-of-line runs
# its command with no input and sets the clipboard, copy-selection sets the
# clipboard, and no buffer is made.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -f "$DIR/out"; rmdir "$DIR"' 0 1 15

fail() { echo "$1"; exit 1; }

# wait_for WANT COMMAND...: wait until the output of the command is WANT.
wait_for()
{
	want=$1
	shift
	i=0
	until [ "$("$@" 2>/dev/null)" = "$want" ]; do
		i=$((i + 1))
		[ $i -lt 50 ] || return 1
		sleep 0.1
	done
}

first_line() { $TMUX capture-pane -p -t 0 | head -n 1; }

$TMUX new -d -x40 -y5 'echo hello; sleep 100' || fail "new"
wait_for hello first_line || fail "no text in the pane"
$TMUX set -g mode-keys emacs || fail "mode-keys"
$TMUX set-hook -g pane-set-clipboard 'set -ag @clip x' || fail "set-hook"
$TMUX copy-mode || fail "copy-mode"
$TMUX send -X top-line || fail "top-line"
$TMUX send -X end-of-line || fail "end-of-line"

$TMUX send -X copy-pipe-end-of-line "cat >$DIR/out; echo done >>$DIR/out" ||
    fail "copy-pipe-end-of-line"
wait_for done cat "$DIR/out" ||
    fail "copy-pipe-end-of-line: the command did not run, or it had input"
wait_for x $TMUX show -gv @clip || fail "copy-pipe-end-of-line: no clipboard"

$TMUX send -X begin-selection || fail "begin-selection"
$TMUX send -X copy-selection || fail "copy-selection"
wait_for xx $TMUX show -gv @clip || fail "copy-selection: no clipboard"

[ -z "$($TMUX list-buffers)" ] || fail "a buffer was made"
exit 0
