#!/bin/sh

# display-popup: a popup that is 3 columns wide has a border, and the server
# does not stop. The title of a popup is drawn in the width of the popup less 4.
# C computes this width in unsigned arithmetic: for a popup of 3 columns it
# wraps to a very large width, so the whole title is drawn and the screen of
# the popup cuts it at the border (tmux 3.8 shows "┌─a"). Here the width stops
# at 0 (see popup-title-wide.sh), so a popup of 3 columns has no title, as a
# popup of 4 columns has a title of no width.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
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

# The client is 20 by 8 in a window of the outer server, with no status line.
$TMUX new-session -d -s s -x 20 -y 8 sleep 100 || fail "new-session failed"
$TMUX set -g status off || fail "set failed"
$TMUX2 new-session -d -x 20 -y 8 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# pop WANT ARGS...: display-popup with the arguments, at the top left (-x 0
# -y H), puts the lines WANT (the lines are separated by "|") at the top of the
# outer screen. The server must be alive after it.
pop()
{
	want=$1
	shift
	$TMUX display-popup -c "$C" -x 0 "$@" -E 'sleep 100' >/dev/null 2>&1 &
	pid=$!
	n=0
	while :; do
		got=$($TMUX2 capture-pane -p | sed 's/ *$//' | head -n "$(printf '%s\n' "$want" | tr '|' '\n' | wc -l | tr -d ' ')" | tr '\n' '|')
		got=${got%|}
		[ "$got" = "$want" ] && break
		n=$((n + 1))
		[ $n -le 50 ] || break
		sleep 0.1
	done
	alive=$($TMUX display-message -p ok 2>/dev/null)
	$TMUX display-popup -c "$C" -C >/dev/null 2>&1
	wait "$pid" 2>/dev/null
	[ "$alive" = ok ] || fail "display-popup $*: the server stopped"
	[ "$got" = "$want" ] || fail "display-popup $*: got '$got', want '$want'"
	n=0
	until [ "$($TMUX2 capture-pane -p | sed 's/ *$//' | head -n 1)" = "" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "display-popup $*: the popup is not closed"
		sleep 0.1
	done
}

pop '┌─┐|│ │|└─┘' -y 2 -w 3 -h 3
pop '┌─┐|│ │|│ │|└─┘' -y 3 -w 3 -h 4
pop '┌─┐|│ │|│ │|│ │|└─┘' -y 4 -w 3 -h 5
pop '╔═╗|║ ║|║ ║|╚═╝' -y 3 -w 3 -h 4 -b double
pop '╭─╮|│ │|│ │|╰─╯' -y 3 -w 3 -h 4 -b rounded
pop '┌─┐|│ │|│ │|└─┘' -y 3 -w 3 -h 4 -T abcdefgh
pop '╔═╗|║ ║|║ ║|╚═╝' -y 3 -w 3 -h 4 -T abcdefgh -b double
pop '┌──┐|│  │|└──┘' -y 2 -w 4 -h 3 -T abcdefgh
pop '┌─a─┐|│   │|└───┘' -y 2 -w 5 -h 3 -T abcdefgh

exit 0
