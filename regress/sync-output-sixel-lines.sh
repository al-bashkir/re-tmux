#!/bin/sh

# Fails on tmux 3.8 on purpose: it removes an image that the lines reach.
# Insert line and delete line in a synchronized update while the pane shows a
# sixel image. After the update, the text of the terminal is that of the pane,
# and a full redraw draws the image again, also if the lines moved a part of
# it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
stop_servers

D=$(mktemp -d) || exit 1
OUT=$D/out
trap 'rm -rf $D; stop_servers' 0 1 15

fail() { echo "$1"; exit 1; }

: >$D/stream
$TMUX new -d -x40 -y10 "tail -f $D/stream" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -as terminal-features ',*:kittygraphics@' || exit 1
$TMUX set -g set-titles on || exit 1
$TMUX set -g set-titles-string '#{pane_title}' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX -T sixel attach" || exit 1
wait_for_clients 1 $TMUX || fail "the client did not attach"
CLIENT=$($TMUX list-clients -F '#{client_name}')
$TMUX2 pipe-pane -O "cat >>$OUT" || exit 1

# 3 cells of 32 pixels high.
IMG='\033P0;1q"1;1;4;3#0;2;100;0;0#0~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~\033\\'

# The pane wrote the title N and the client has all of it.
written() {
	[ -f $OUT ] && tr '\007' '@' <$OUT | grep -aq ";D$1@"
}

# The images that a full redraw sends to the terminal.
images() {
	: >$OUT
	$TMUX refresh-client -t "$CLIENT" || fail "refresh-client"
	i=0
	last=-1
	same=0
	while [ $same -lt 3 ]; do
		i=$((i + 1))
		[ $i -lt 300 ] || fail "no redraw"
		size=$(wc -c <$OUT)
		if [ "$size" -gt 0 ] && [ "$size" = "$last" ]; then same=$((same + 1)); else same=0; fi
		last=$size
		sleep 0.1
	done
	tr '\033' '@' <$OUT | grep -ao '@P[0-9;]*q"1;1;4;[0-9]*' | wc -l
}

outer() {
	$TMUX2 capture-pane -p | tr '\n' '|'
}

inner() {
	$TMUX capture-pane -p | tr '\n' '|'
}

c=0
# check NAME OUTPUT IMAGES: draw the image and four lines of text below it,
# make the change of OUTPUT in a synchronized update, then compare.
check() {
	c=$((c + 1))
	printf "\033[2J\033[H$IMG\033[5;1Hfive\r\nsix\r\nseven\r\neight\033]2;D$c\007" >>$D/stream
	wait_until written $c || fail "$1: no output"
	c=$((c + 1))
	printf "\033[?2026h$2\033[?2026l\033]2;D$c\007" >>$D/stream
	wait_until written $c || fail "$1: no update"
	wait_for_output "$(inner)" outer || fail "$1: '$(outer)', not '$(inner)'"
	got=$(images)
	[ "$got" -eq $3 ] || fail "$1: $got images, not $3"
	wait_for_output "$(inner)" outer ||
		fail "$1 redrawn: '$(outer)', not '$(inner)'"
}

check "insert below" '\033[6;1H\033[L' 1
check "delete below" '\033[6;1H\033[M' 1
check "insert above" '\033[1;1H\033[L' 1
# The image is in two parts after the delete of a row in it.
check "delete in image" '\033[2;1H\033[M' 2

exit 0
