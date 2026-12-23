#!/bin/sh
# Fails on tmux 3.8 on purpose: there cursor-left stops on the second cell of a wide character.

# copy-mode: cursor-left goes over the second cell of a wide character, also
# from the start of a line that the line before has wrapped to.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export TERM LC_ALL
. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
stop_server $TMUX
trap '$TMUX kill-server 2>/dev/null' EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# Line 0 is "ab中cd"; line 1 ends with a wide character and wraps to line 2.
$TMUX new -d -x10 -y5 "printf 'ab中cd\r\n12345678中xy'; sleep 100" || exit 1
ready() { $TMUX capture-pane -p | grep -q '^xy'; }
wait_until ready || fail "no text"
$TMUX copy-mode || exit 1

x() { $TMUX send -X "$@"; }
at() { $TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}'; }
want() { [ "$(at)" = "$1" ] || fail "$2: cursor at $(at), want $1"; }

x history-top
x start-of-line
x cursor-right
x cursor-right
x cursor-right
want 4,0 "after the wide character"
x cursor-left
want 2,0 "onto the wide character"
x cursor-left
want 1,0 "before the wide character"

x cursor-down
x cursor-down
# start-of-line would go to the start of line 1: go left to column 0 instead.
x cursor-left
want 0,2 "start of the wrapped line"
x cursor-left
want 10,1 "end of the line before"
x cursor-left
want 8,1 "over the wide character at the end"

exit 0
