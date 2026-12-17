#!/bin/sh

# A colour with a byte that is not ASCII after "#", "colour" or "color" is an
# invalid colour, as in tmux 3.8, and the server does not exit. A colour "#"
# with six bytes is valid only if all six are hexadecimal digits. This covers
# a style option, a colour option, and a pane title that the default
# status-right shows: the status line reads #[...] in it as a style.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1

e=$(printf '\303\251')
ff=$(printf '\377')

for v in "colou${e}x" "colo${e}" "color${e}e" "#a${e}123" "#+1+2+3" "#12345g"; do
	out=$($TMUX set -g status-style "fg=$v" 2>&1)
	[ "$out" = "invalid style: fg=$v" ] || fail "status-style fg=$v: '$out'"
	out=$($TMUX set -g cursor-colour "$v" 2>&1)
	[ "$out" = "invalid colour: $v" ] || fail "cursor-colour $v: '$out'"
done

# A byte that is not valid UTF-8. Only the result is checked here, not the
# text of the error.
$TMUX set -g status-style "fg=colou${ff}1" 2>/dev/null && fail "status-style 0xff"
$TMUX set -g cursor-colour "colou${ff}1" 2>/dev/null && fail "cursor-colour 0xff"
$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited (0xff)"

for v in COLOUR7 color200 '#A0b1C2'; do
	$TMUX set -g status-style "fg=$v" || fail "status-style fg=$v"
	out=$($TMUX show -gv status-style)
	[ "$out" = "fg=$v" ] || fail "status-style fg=$v: '$out'"
done
$TMUX set -gu status-style || exit 1

# The pane title has an invalid colour in a style. An attached client draws
# the status line with it.
$TMUX select-pane -T "#[fg=colou${e}x]T" || exit 1
$TMUX2 new -d -x60 -y12 "TMUX= $TEST_TMUX -f/dev/null -Ltest attach" || fail "outer"
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no client"
	sleep 0.1
done
n=0
while ! $TMUX2 capturep -p | grep -q '"T"'; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no title in the status line: '$($TMUX2 capturep -p | tail -1)'"
	sleep 0.1
done
$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
