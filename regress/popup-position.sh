#!/bin/sh

# Fails on tmux 3.8 on purpose: display-popup is a pane after tmux 3.8, so it is placed and sized in the window, not on the client.
#
# display-popup: the place and size of the popup on the screen of the client.
# The window has 23 lines: the status line is not part of it.
# -x and -y are a number, a percentage or a format, or one of C (the centre),
# R (the right), P (the pane), M (the mouse), W (the window) and S (the status
# line); a popup that does not fit in the client is moved in, and -y is the
# line under the popup. -w and -h are a number or a percentage. A size
# that is too large, too small or not a number is an error, and a popup of
# less than 3 columns or lines is not drawn. The default is 50% by 50%.
# The popup is found by the corners of its border on the screen of the
# outer server.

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

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# corner: the place of the popup on the outer screen (row and column from 0,
# width and height), or nothing if there is none.
corner()
{
	scr=$($TMUX2 capture-pane -p)
	row=$(printf '%s\n' "$scr" | grep -n '┌' | head -n 1 | cut -d: -f1)
	[ -n "$row" ] || return 1
	line=$(printf '%s\n' "$scr" | sed -n "${row}p")
	col=$(printf '%s' "${line%%┌*}" | wc -m)
	width=$(printf '%s' "$line" | sed 's/^[^┌]*\(┌[^┐]*┐\).*$/\1/' | wc -m)
	last=$(printf '%s\n' "$scr" | grep -n '└' | tail -n 1 | cut -d: -f1)
	echo "row=$((row - 1)) col=$col width=$width height=$((last - row + 1))"
}

# pop WANT ARGS...: display-popup with the arguments puts the popup at WANT
# (see corner), or gives the error WANT (the text after "error: ") or, with
# "none", puts no popup on the screen.
pop()
{
	want=$1
	shift
	$TMUX display-popup -c "$C" "$@" -E 'sleep 100' >/dev/null 2>"$OUT/err" &
	pid=$!
	n=0
	got=
	while :; do
		got=$(corner) && break
		if ! kill -0 "$pid" 2>/dev/null; then
			got=$(corner) || got=none
			break
		fi
		n=$((n + 1))
		[ $n -le 50 ] || break
		sleep 0.1
	done
	if [ "$got" = none ] && [ -s "$OUT/err" ]; then
		got="error: $(cat "$OUT/err")"
	fi
	$TMUX display-popup -c "$C" -C >/dev/null 2>&1
	wait "$pid" 2>/dev/null
	[ "$got" = "$want" ] || fail "display-popup $*: got '$got', want '$want'"
	n=0
	while corner >/dev/null; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "display-popup $*: the popup is not closed"
		sleep 0.1
	done
}

# The client is 80 by 24 in a window of the outer server, with the status
# line on. The window has a pane on the left and two on the right; the active
# pane is the one at the bottom right (its left is column 41, its top row 13).
$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX split-window -d -h -t s: sleep 100 || fail "split-window failed"
$TMUX split-window -d -v -t s:0.1 sleep 100 || fail "split-window failed"
$TMUX select-pane -t s:0.2 || fail "select-pane failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# -x: the columns.
pop "row=0 col=29 width=20 height=5" -x C -y 3 -w 20 -h 5
pop "row=0 col=60 width=20 height=5" -x R -y 3 -w 20 -h 5
pop "row=0 col=41 width=20 height=5" -x P -y 3 -w 20 -h 5
pop "row=0 col=0 width=20 height=5" -x M -y 3 -w 20 -h 5
pop "row=0 col=4 width=20 height=5" -x W -y 3 -w 20 -h 5
pop "row=0 col=0 width=20 height=5" -x 0 -y 3 -w 20 -h 5
pop "row=0 col=5 width=20 height=5" -x 5 -y 3 -w 20 -h 5
pop "row=0 col=60 width=20 height=5" -x 70 -y 3 -w 20 -h 5
pop "row=0 col=60 width=20 height=5" -x 79 -y 3 -w 20 -h 5
pop "row=0 col=60 width=20 height=5" -x 100 -y 3 -w 20 -h 5
pop "row=0 col=0 width=20 height=5" -x -3 -y 3 -w 20 -h 5
pop "row=0 col=50 width=20 height=5" -x 50% -y 3 -w 20 -h 5
pop "row=0 col=60 width=20 height=5" -x 100% -y 3 -w 20 -h 5
pop "row=0 col=41 width=20 height=5" -x '#{pane_left}' -y 3 -w 20 -h 5
pop "row=0 col=0 width=20 height=5" -x abc -y 3 -w 20 -h 5

# -y: the last line of the popup.
pop "row=8 col=10 width=20 height=5" -x 10 -y C -w 20 -h 5
pop "row=18 col=10 width=20 height=5" -x 10 -y P -w 20 -h 5
pop "row=18 col=10 width=20 height=5" -x 10 -y S -w 20 -h 5
pop "row=0 col=10 width=20 height=5" -x 10 -y M -w 20 -h 5
pop "row=18 col=10 width=20 height=5" -x 10 -y W -w 20 -h 5
pop "row=0 col=10 width=20 height=5" -x 10 -y 0 -w 20 -h 5
pop "row=0 col=10 width=20 height=5" -x 10 -y 2 -w 20 -h 5
pop "row=5 col=10 width=20 height=5" -x 10 -y 10 -w 20 -h 5
pop "row=14 col=10 width=20 height=5" -x 10 -y 19 -w 20 -h 5
pop "row=18 col=10 width=20 height=5" -x 10 -y 24 -w 20 -h 5
pop "row=18 col=10 width=20 height=5" -x 10 -y 100 -w 20 -h 5
pop "row=0 col=10 width=20 height=5" -x 10 -y -1 -w 20 -h 5
pop "row=18 col=10 width=20 height=5" -x 10 -y 50% -w 20 -h 5
pop "row=7 col=10 width=20 height=5" -x 10 -y '#{pane_top}' -w 20 -h 5
pop "row=0 col=10 width=20 height=5" -x 10 -y abc -w 20 -h 5

# -w and -h.
pop "none" -x 5 -y 3 -w 1 -h 5
pop "none" -x 5 -y 3 -w 2 -h 5
pop "row=0 col=5 width=4 height=5" -x 5 -y 3 -w 4 -h 5
pop "row=0 col=5 width=10 height=5" -x 5 -y 3 -w 10 -h 5
pop "row=0 col=5 width=40 height=5" -x 5 -y 3 -w 50% -h 5
pop "row=0 col=0 width=80 height=5" -x 5 -y 3 -w 100% -h 5
pop "error: width too large" -x 5 -y 3 -w 150% -h 5
pop "error: width too large" -x 5 -y 3 -w 200 -h 5
pop "error: width too small" -x 5 -y 3 -w 0 -h 5
pop "error: width too small" -x 5 -y 3 -w -5 -h 5
pop "error: width invalid" -x 5 -y 3 -w abc -h 5
pop "none" -x 5 -y 3 -w 20 -h 1
pop "none" -x 5 -y 3 -w 20 -h 2
pop "row=0 col=5 width=20 height=3" -x 5 -y 3 -w 20 -h 3
pop "row=0 col=5 width=20 height=10" -x 5 -y 3 -w 20 -h 10
pop "row=0 col=5 width=20 height=11" -x 5 -y 3 -w 20 -h 50%
pop "row=0 col=5 width=20 height=23" -x 5 -y 3 -w 20 -h 100%
pop "error: height too large" -x 5 -y 3 -w 20 -h 200
pop "error: height too small" -x 5 -y 3 -w 20 -h 0
pop "error: height too small" -x 5 -y 3 -w 20 -h -5
pop "error: height invalid" -x 5 -y 3 -w 20 -h abc

# The defaults, and the forms together.
pop "row=5 col=19 width=40 height=11"
pop "row=7 col=24 width=30 height=8" -w 30 -h 8
pop "row=7 col=24 width=30 height=8" -x C -y C -w 30 -h 8
pop "row=15 col=50 width=30 height=8" -x R -y S -w 30 -h 8
pop "row=15 col=41 width=30 height=8" -x P -y P -w 30 -h 8

exit 0
