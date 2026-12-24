#!/bin/sh
# Fails on tmux 3.8 on purpose: it does not draw the visible part there.

# A SIXEL image in a floating pane that starts left of or above the window: the
# terminal gets the part of the image that the window shows.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc
stop_server $TMUX
stop_server $TMUX2

D=$(mktemp -d) || exit 1
cleanup()
{
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$D"
}
trap cleanup EXIT
fail()
{
	echo "$*" >&2
	exit 1
}

# An image of 10 by 6 cells (of 16 by 32 pixels).
{
	printf '\033[H\033Pq"1;1;160;192#1;2;100;0;0#2;2;0;100;0'
	i=0
	while [ $i -lt 32 ]; do
		printf '#1!80~#2!80~-'
		i=$((i + 1))
	done
	printf '\033\\'
} >"$D/image"

$TMUX new -d -x60 -y20 'sleep 100' \; set -g status off \; set -g window-size manual \; \
	set -as terminal-features ',*:kittygraphics@' ||
	exit 1
$TMUX2 new -d -x60 -y20 "env TERM=xterm-256color $TMUX -T sixel attach" \; \
	set -g status off || exit 1
wait_for_clients 1 $TMUX || exit 1
$TMUX2 pipe-pane -O "cat >>$D/out" || exit 1

has() { grep -aqF -- "$1" "$D/out"; }

# show X Y WIDTH HEIGHT: a pane at X,Y draws the image; the terminal gets an
# image of WIDTH by HEIGHT pixels.
show()
{
	rm -f "$D/go"
	: >"$D/out"
	# -X and -Y are the place of the border.
	pane=$($TMUX new-pane -d -PF '#{pane_id}' -x 20 -y 10 -X $(($1 - 1)) -Y $(($2 - 1)) \
		"while [ ! -e $D/go ]; do sleep 0.05; done; cat $D/image; printf done; exec sleep 100") ||
		fail "new-pane $1,$2"
	[ "$($TMUX display -p -t "$pane" '#{pane_left},#{pane_top}')" = "$1,$2" ] ||
		fail "place of the pane at $1,$2"
	: >"$D/go"
	# The new image records no damage for a pane that starts outside the window: a full redraw
	# draws it.
	wait_for_output done sh -c "$TMUX capture-pane -p -t '$pane' | grep -o done" || exit 1
	$TMUX refresh-client -t "$($TMUX list-clients -F '#{client_name}')" || fail "refresh-client"
	wait_until has "q\"1;1;$3;$4" ||
		fail "pane at $1,$2: no image of $3x$4: $(grep -ao 'q"[0-9;]*' "$D/out")"
}
gone()
{
	$TMUX display -p alive >/dev/null || fail "no server"
	$TMUX kill-pane -t "$pane" || exit 1
}

# Inside the window, and over the right edge.
show 10 3 160 192
gone
show 55 3 80 192
gone

# Over the left edge: the right part of the image, at the first column.
show -5 3 80 192
# Only the green half is left: register 1 is green, register 0 (red) draws nothing.
! has '#0!' && has '#1;2;0;100;0#1!80~' || fail "not the right half"
# The cursor goes to the row from column 0: it stays in column 0.
grep -aq "$(printf '\033\\[4d\033P')" "$D/out" ||
	fail "not at column 0: $(grep -ao '.\{0,40\}q"1;1;80' "$D/out" | cat -v)"
gone
show -2 3 128 192
gone

# Over the top edge, and over both.
show 10 -4 160 64
gone
show -8 -4 32 64
gone

# A program that clears its screen there.
pane=$($TMUX new-pane -d -PF '#{pane_id}' -x 20 -y 8 -X -8 -Y -4 \
	"printf '\033[44mtext\033[2J\033[3;3H\033[1J\033[J\033[5;1H\033[2K'; printf '\033]2;cleared\033\\\\'; exec sleep 100") ||
	fail "new-pane"
wait_for_output cleared $TMUX display -p -t "$pane" '#{pane_title}' || exit 1
gone

exit 0
