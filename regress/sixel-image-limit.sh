#!/bin/sh

# All panes share one list of sixel images, and it holds 19 images: when the
# 20th image is added, the oldest image of any pane is deleted. A full redraw
# shows which images are left. The images go to two panes in turn.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

D=$(mktemp -d)
OUT=$D/out
trap "rm -rf $D; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

# Each pane shows what is added to its file.
: >$D/a
: >$D/b
$TMUX new -d -x80 -y24 "tail -f $D/a" || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -h "tail -f $D/b" || exit 1
PANE_A=$($TMUX list-panes -F '#{pane_id}' | sed -n 1p)
PANE_B=$($TMUX list-panes -F '#{pane_id}' | sed -n 2p)
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX -T sixel attach" || exit 1
n=0
while [ -z "$($TMUX list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "the client did not attach"
	sleep 0.1
done
CLIENT=$($TMUX list-clients -F '#{client_name}')
# What the client writes to its terminal is the output of the outer pane.
$TMUX2 pipe-pane -O "cat >>$OUT" || exit 1

# add K: image K (a colour of red K) goes to pane A when K is odd, to pane B when
# K is even, and the pane gets the title I<K> after it. Wait for the title.
add() {
	if [ $(($1 % 2)) = 1 ]; then file=$D/a; pane=$PANE_A; else file=$D/b; pane=$PANE_B; fi
	printf "\033P0;1q\"1;1;4;3#0;2;$1;0;0#0~~~~\033\\\\\033]2;I$1\007" >>$file
	i=0
	while [ "$($TMUX display -p -t $pane '#{pane_title}')" != "I$1" ]; do
		i=$((i + 1))
		[ $i -lt 300 ] || fail "image $1: the pane did not finish"
		sleep 0.1
	done
}

# check WANT: redraw all, and compare the red values of the images that the
# outer terminal gets, in number order, with WANT (words).
check() {
	: >$OUT
	$TMUX refresh-client -t "$CLIENT" || fail "$1: refresh-client"
	i=0
	last=-1
	same=0
	while [ $same -lt 3 ]; do
		i=$((i + 1))
		[ $i -lt 300 ] || fail "$1: no redraw"
		size=$(wc -c <$OUT)
		if [ "$size" -gt 0 ] && [ "$size" = "$last" ]; then same=$((same + 1)); else same=0; fi
		last=$size
		sleep 0.2
	done
	got=$(grep -ao '#0;2;[0-9]*;0;0#' $OUT | sed 's/#0;2;\([0-9]*\);0;0#/\1/' | sort -n | tr '\n' ' ')
	[ "$got" = "$2 " ] || fail "$1: got '$got', want '$2 '"
}

k=1
while [ $k -le 19 ]; do add $k; k=$((k + 1)); done
check "19 images" "1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19"
add 20
check "20 images" "2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20"
add 21
check "21 images" "3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21"

exit 0
