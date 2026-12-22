#!/bin/sh

# What the outer terminal gets after a sixel image is scrolled, cut or
# overwritten in the pane. The pane has an image of 3 rows, one column wide, at
# the top left. After each change a full redraw (refresh-client) shows if the
# image is still in the pane: an image that is cleared, overwritten or scrolled
# off is gone; an image that is scrolled off in part is drawn again with the
# rows that are left; an image that the change does not reach is drawn as it
# was. Text on a row that has no other text, and a clear of an empty row, do
# not remove the image.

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

# The pane shows what is added to the file stream.
: >$D/stream
$TMUX new -d -x40 -y10 "tail -f $D/stream" || exit 1
$TMUX set -g status off || exit 1
# The client writes the title of the pane after what the pane has drawn.
$TMUX set -g set-titles on || exit 1
$TMUX set -g set-titles-string '#{pane_title}' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX -T sixel attach" || exit 1
n=0
while [ -z "$($TMUX list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "the client did not attach"
	sleep 0.1
done
CLIENT=$($TMUX list-clients -F '#{client_name}')
# What the client writes to its terminal is the output of the outer pane.
$TMUX2 pipe-pane -O "cat >>$OUT" || exit 1

# 12 rows of 6 pixels: 72 pixels, 3 cells of 32 pixels.
IMG='\033P0;1q"1;1;4;3#0;2;100;0;0#0~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~-~~~~\033\\'
# What the outer terminal gets for it (ESC is written as @).
DRAWN='[H@P9;1q"1;1;4;3#0;2;100;0;0#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~----'

# case NAME OUTPUT WANT: clear the pane, draw the image, print OUTPUT, redraw
# all, and compare the images that the outer terminal gets with WANT.
c=0
case_() {
	c=$((c + 1))
	printf "\033[2J\033[H$IMG$2\033]2;D$c\007" >>$D/stream
	# All that the pane has drawn must be out before the file is emptied.
	i=0
	while ! tr '\007' '@' 2>/dev/null <$OUT | grep -aq ";D$c@"; do
		i=$((i + 1))
		[ $i -lt 300 ] || fail "$1: the pane did not finish"
		sleep 0.1
	done
	: >$OUT
	$TMUX refresh-client -t "$CLIENT" || fail "$1: refresh-client"
	# Wait until the outer terminal has the redraw and it does not grow.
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
	got=$(tr '\033' '@' <$OUT | grep -ao '\(\[[0-9;]*H\)\{0,1\}@P[0-9;]*q"1;1;4;[0-9]*#0;2;100;0;0#0[^@]*')
	[ "$got" = "$3" ] || fail "$1: got '$got', want '$3'"
}

# The image stays when the change does not reach it.
case_ none '' "$DRAWN"
case_ el-below '\033[5;1H\033[K' "$DRAWN"
case_ ed-below '\033[5;1H\033[J' "$DRAWN"
case_ il-below '\033[5;1H\033[L' "$DRAWN"
case_ dl-below '\033[5;1H\033[M' "$DRAWN"
case_ ich-below '\033[5;1H\033[@' "$DRAWN"
case_ text-beside '\033[2;5Hx' "$DRAWN"

# The image goes when the change reaches one of its rows or cells.
case_ el-text '\033[2;6Hxyz\033[2;1H\033[K' ''
case_ ed-below-in '\033[2;1H\033[J' ''
case_ ed-above '\033[5;1H\033[1J' ''
case_ ed-all '\033[2J' ''
case_ il-in '\033[2;1H\033[L' ''
case_ dl-in '\033[2;1H\033[M' ''
case_ ech-in '\033[2;6H\033[X' ''
case_ text-over '\033[2;1Hx' ''

# A scroll of 1 or 2 rows (the pane has 10 rows) cuts the image to the rows
# that stay, from the bottom. A scroll of 3 rows takes it off.
UP1='[H@P9;1q"1;1;4;0#0;2;100;0;0#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4N----'
UP2='[H@P9;1q"1;1;4;0#0;2;100;0;0#0!4~-#0!4B----'
case_ linefeed-1 '\033[10;1H\n' "$UP1"
case_ linefeed-2 '\033[10;1H\n\n' "$UP2"
case_ linefeed-3 '\033[10;1H\n\n\n' ''
case_ scroll-1 '\033[1S' "$UP1"
case_ scroll-2 '\033[2S' "$UP2"
case_ scroll-3 '\033[3S' ''

# A second image, lower in the pane, moves up with the scroll; the first one is
# cut. The second one is drawn from row 3.
case_ moved "\033[5;1H$IMG\033[9;1H\033[2S" "$UP2
[3;1H@P9;1q\"1;1;4;3#0;2;100;0;0#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~-#0!4~----"

exit 0
