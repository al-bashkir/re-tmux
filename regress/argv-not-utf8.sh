#!/bin/sh

# Bytes that are not UTF-8 must not crash the client or the server: in
# arguments, in shell output and in the client working directory.
# As tmux 3.8 does, a session or window name with such a byte is refused,
# while a path and the text of a command keep their raw bytes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
DIR=$(mktemp -d)
trap "rm -f $TMP; rm -rf $DIR" 0 1 15

bad=$(printf 'a\377b')

check() {
	"$@" >/dev/null 2>$TMP || { cat $TMP; exit 1; }
	grep -q panicked $TMP && { cat $TMP; exit 1; }
	$TMUX has 2>/dev/null || exit 1
}

# refuse COMMAND...: the command fails, the server does not crash and it has
# the one session and window it had.
refuse() {
	"$@" >/dev/null 2>$TMP && { echo "$*: not refused"; exit 1; }
	grep -q panicked $TMP && { cat $TMP; exit 1; }
	grep -q '^invalid .* name: ' $TMP || { echo "$*: got $(cat $TMP)"; exit 1; }
	$TMUX has 2>/dev/null || exit 1
	[ "$($TMUX ls | wc -l)" = 1 ] || exit 1
	[ "$($TMUX lsw | wc -l)" = 1 ] || exit 1
}

check $TMUX -f/dev/null new -d -s ok -x80 -y24
refuse $TMUX new -d -s "$bad"
refuse $TMUX neww -d -n "$bad"
refuse $TMUX renamew "$bad"
check $TMUX run "printf '$bad'"
# The command text is parsed with a byte that is not UTF-8: only no crash.
$TMUX if true "set -g @y $bad" >/dev/null 2>$TMP
grep -q panicked $TMP && { cat $TMP; exit 1; }
$TMUX has 2>/dev/null || exit 1

mkdir "$DIR/$bad" || exit 1
(cd "$DIR/$bad" && check $TMUX neww -d "pwd >$DIR/out; sleep 1") || exit 1
sleep 0.5
[ "$(cat $DIR/out)" = "$(cd "$DIR/$bad" && pwd)" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
