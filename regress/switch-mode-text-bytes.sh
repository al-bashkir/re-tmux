#!/bin/sh

# The text of a row of switch-mode comes from the format as bytes: a byte that
# is not valid UTF-8 (here 0x80 and 0xe9, from a user option in the format
# given with -F) is not drawn, as it is in any text that is drawn, and the
# text around it is.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX_TMPDIR=$D
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}

$TMUX new -d -x60 -y10 -s one cat || fail "new"
$TMUX set -g @u "$(printf 'a\200b \351 c')" || fail "set"
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX -u attach" || fail "attach"
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
done

$TMUX switch-mode -w -F '#{@u}|#{session_name}' || fail "switch-mode"
n=0
while [ "$($TMUX2 capture-pane -p | head -1)" != "ab  c|one" ]; do
	n=$((n + 1))
	[ $n -lt 50 ] || fail "row: '$($TMUX2 capture-pane -p | head -1 | od -c | head -3)'"
	sleep 0.1
done

$TMUX display -p alive >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
rm -rf "$D"
exit 0
