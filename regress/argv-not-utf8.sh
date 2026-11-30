#!/bin/sh

# Bytes that are not UTF-8 must not crash the client or the server: in
# arguments, in shell output and in the client working directory.
# C tmux keeps such bytes. tmux-rs formats work on Rust strings, so a bad
# byte in a name becomes U+FFFD (then escaped by session_check_name); only
# check that the name keeps its valid parts. Paths keep their raw bytes.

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

check $TMUX -f/dev/null new -d -s "$bad" -x80 -y24
case "$($TMUX ls -F '#{session_name}')" in a?*b) ;; *) exit 1 ;; esac
check $TMUX neww -d -n "$bad"
check $TMUX renamew "$bad"
check $TMUX run "printf '$bad'"
check $TMUX if true "set -g @y $bad"

mkdir "$DIR/$bad" || exit 1
(cd "$DIR/$bad" && check $TMUX neww -d "pwd >$DIR/out; sleep 1") || exit 1
sleep 0.5
[ "$(cat $DIR/out)" = "$(cd "$DIR/$bad" && pwd)" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
