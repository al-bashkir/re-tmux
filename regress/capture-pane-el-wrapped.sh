#!/bin/sh

# Fails on tmux 3.8 on purpose: an erase after the last cell of a wrapped line keeps it wrapped.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"

DIR=$(test_tmpdir) || exit 1

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# The wide character does not fit in 10 columns: the reflow wraps the line after
# 9 cells. The pane then erases from the tenth column of that line. The first line
# of the pane goes into the history with the reflow.
$TMUX kill-server 2>/dev/null
$TMUX new-session -d -x11 -y4 \
    "printf 'first\r\nabcdefghi\344\270\255\033]2;written\007'; \
     while [ ! -e '$DIR/go' ]; do sleep 0.05; done; \
     printf '\033[1;10H\033[K\033]2;erased\007'; sleep 100" || exit 1
wait_for_output written $TMUX display-message -p '#{pane_title}' || exit 1
$TMUX resize-window -x10 || exit 1
wait_for_output 10 $TMUX display-message -p '#{pane_width}' || exit 1
: >"$DIR/go"
wait_for_output erased $TMUX display-message -p '#{pane_title}' || exit 1

actual=$($TMUX capture-pane -pJ -S0 -E1 | sed 's/ *$//')
expected=$(printf 'abcdefghi\n\344\270\255')
[ "$actual" = "$expected" ] || fail "lines are joined: $actual"
exit 0
