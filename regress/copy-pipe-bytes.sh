#!/bin/sh

# The command of the copy mode commands copy-pipe, copy-pipe-line,
# copy-pipe-end-of-line and pipe is expanded as a format and keeps its bytes
# that are not valid UTF-8, as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

bad=$(printf 'a\377b')

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15

$TMUX new -d -x80 -y10 'printf "hello\n"; sleep 100' || fail "new"
i=0
while [ $i -lt 50 ]; do
	[ "$($TMUX capture-pane -p -t 0 | head -n 1)" = hello ] && break
	sleep 0.1
	i=$((i + 1))
done
$TMUX copy-mode || fail "copy-mode"
$TMUX send -X top-line || fail "top-line"

# wait_file NAME: wait until the command has made the file NAME followed by the
# bytes a, 0xff, b. When the byte is changed, the file has another name.
wait_file() {
	i=0
	while [ $i -lt 50 ]; do
		[ -f "$DIR/$1$bad" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$1: no file with the name '$1' and the bytes a 0xff b (is the byte changed?)"
}

$TMUX send -X select-line || fail "select-line"
$TMUX send -X copy-pipe "cat >'$DIR/cp$bad'" || fail "copy-pipe"
wait_file cp
$TMUX send -X copy-pipe-line "cat >'$DIR/cpl$bad'" || fail "copy-pipe-line"
wait_file cpl
$TMUX send -X copy-pipe-end-of-line "cat >'$DIR/cpe$bad'" || fail "copy-pipe-end-of-line"
wait_file cpe
$TMUX send -X select-line || fail "select-line"
$TMUX send -X pipe-no-clear "cat >'$DIR/pn$bad'" || fail "pipe-no-clear"
wait_file pn

$TMUX kill-server 2>/dev/null
exit 0
