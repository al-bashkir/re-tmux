#!/bin/sh

# The styles list=focus and list=left-marker, outside a list, change nothing:
# the text after them is drawn as before. (tmux 3.8 ends the switch of the
# list state there and goes on with the text.)

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 60 -y 5 cat || fail "new-session failed"
$TMUX set -g status-interval 0 || fail "set status-interval failed"
$TMUX2 new-session -d -s o -x 60 -y 5 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# text: the status line (the last row of the outer pane) with no space at the
# start and the end.
text() { $TMUX2 capture-pane -p -t o | sed -n '5p' | sed -e 's/^ *//' -e 's/ *$//'; }

# check NAME WANT FORMAT: the status format line is FORMAT, and the status
# line shows WANT (wait at most 5 s).
check()
{
	$TMUX set -g 'status-format[0]' "$3" || fail "$1: set status-format failed"
	n=0
	while [ "$(text)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the status line is '$(text)', want '$2'"
		sleep 0.1
	done
}

check "plain" "ABC" "ABC"
check "focus outside a list" "ABC" 'A#[list=focus]B#[default]C'
check "left marker outside a list" "A<C" 'A#[list=left-marker]<#[default]C'
check "right marker outside a list" "A>C" 'A#[list=right-marker]>#[default]C'

stop_server $TMUX2 || fail "the outer server does not stop"
stop_server $TMUX || fail "the server does not stop"
exit 0
