#!/bin/sh

# display-menu: the place of the menu in the window of the client. -x and -y
# are a number or a format, or one of C (the centre), R (the right), P (the
# pane), M (the mouse), L (the last menu), W (the window) and S (the status
# line); a menu that does not fit is moved in, and -y is the line under the
# menu. The menu is found by the corners of its border on the screen of the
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

# corner: the place of the menu on the outer screen (row and column from 0,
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

# menu WANT ARGS...: display-menu with the arguments (and two items) puts the
# menu at WANT (see corner), or gives the error WANT (the text after "error:
# ").
menu()
{
	want=$1
	shift
	$TMUX display-menu -c "$C" "$@" 'First' f '' 'Second' s '' >/dev/null 2>"$OUT/err" &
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
	$TMUX2 send-keys Escape
	wait "$pid" 2>/dev/null
	[ "$got" = "$want" ] || fail "display-menu $*: got '$got', want '$want'"
	n=0
	while corner >/dev/null; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "display-menu $*: the menu is not closed"
		sleep 0.1
	done
}

# The client is 80 by 24 in a window of the outer server, with the status
# line on. The window has a pane on the left and two on the right; the active
# pane is the one at the bottom right.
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
menu "row=1 col=32 width=14 height=4" -x C -y 5
menu "row=1 col=66 width=14 height=4" -x R -y 5
menu "row=1 col=41 width=14 height=4" -x P -y 5
menu "row=1 col=0 width=14 height=4" -x M -y 5
menu "row=1 col=4 width=14 height=4" -x W -y 5
menu "row=1 col=0 width=14 height=4" -x 0 -y 5
menu "row=1 col=5 width=14 height=4" -x 5 -y 5
menu "row=1 col=66 width=14 height=4" -x 70 -y 5
menu "row=1 col=66 width=14 height=4" -x 100 -y 5
menu "row=1 col=0 width=14 height=4" -x -3 -y 5
menu "row=1 col=41 width=14 height=4" -x '#{pane_left}' -y 5
menu "row=1 col=0 width=14 height=4" -x abc -y 5

# -y: the last line of the menu.
menu "row=9 col=10 width=14 height=4" -x 10 -y C
menu "row=19 col=10 width=14 height=4" -x 10 -y P
menu "row=19 col=10 width=14 height=4" -x 10 -y S
menu "row=0 col=10 width=14 height=4" -x 10 -y M
menu "row=19 col=10 width=14 height=4" -x 10 -y W
menu "row=0 col=10 width=14 height=4" -x 10 -y 0
menu "row=0 col=10 width=14 height=4" -x 10 -y 3
menu "row=6 col=10 width=14 height=4" -x 10 -y 10
menu "row=18 col=10 width=14 height=4" -x 10 -y 22
menu "row=19 col=10 width=14 height=4" -x 10 -y 100
menu "row=0 col=10 width=14 height=4" -x 10 -y -1
menu "row=8 col=10 width=14 height=4" -x 10 -y '#{pane_top}'
menu "row=0 col=10 width=14 height=4" -x 10 -y abc

# The default (the centre), and the title.
menu "row=9 col=32 width=14 height=4"
menu "row=1 col=5 width=29 height=4" -T 'A long title for the menu' -x 5 -y 5

exit 0
