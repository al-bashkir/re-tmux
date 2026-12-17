#!/bin/sh

# PWD of a job (run-shell) keeps the bytes of its directory when they are not valid UTF-8 (here
# 0x80 and 0xe9), as in tmux 3.8: for the directory that was asked for, and for the home directory
# that a job gets when its directory does not exist. A shell shows /proc/$$/environ, the array that
# it was started with: the shell itself would set PWD again from the system if the variable was
# wrong, so the output of `echo $PWD` does not show the bug.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"

cleanup()
{
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

SHOW='tr "\0" "\n" </proc/$$/environ | grep -a ^PWD='

# check NAME HOME CWD WANT: a server with the home directory HOME, a job in CWD, and its PWD.
check()
{
	stop_server $TMUX
	env -i TMUX_TMPDIR="$DIR" PATH=/bin:/usr/bin TERM=screen LC_ALL=C.UTF-8 HOME="$2" \
		$TMUX new-session -d -s t 'sleep 100' || fail "$1: new-session failed"
	$TMUX run-shell -c "$3" "$SHOW" >"$DIR/got" || fail "$1: run-shell failed"
	printf 'PWD=%s\n' "$4" >"$DIR/want"
	cmp -s "$DIR/want" "$DIR/got" ||
		fail "$1: got '$(cat -v "$DIR/got")', want '$(cat -v "$DIR/want")'"
}

mkdir "$DIR/d$(printf '\200')x" "$DIR/h$(printf '\351')x" || exit 1
check cwd "$DIR/home" "$DIR/d$(printf '\200')x" "$DIR/d$(printf '\200')x"
check home "$DIR/h$(printf '\351')x" "$DIR/none" "$DIR/h$(printf '\351')x"
exit 0
